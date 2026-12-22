// SPDX-License-Identifier: GPL-3.0-or-later
//! One version 2 connection to an agent socket: one request at a time.

use std::io::{BufRead, BufReader, Read as _, Write as _};
use std::os::unix::net::UnixStream;
use std::time::Duration;

use anyhow::{Context as _, anyhow, bail};
use koke_ipc::{LineCodec, Value};

/// The longest request and the longest reply, each with its line's end.
pub(crate) const MAX_REQUEST: usize = 16 * 1024;
pub(crate) const MAX_REPLY: usize = 64 * 1024;

/// Why a request has no successful reply.
#[derive(Debug)]
pub(crate) enum CallError {
    /// The other side refused it, and nothing was done.
    Refused { code: String, message: String },
    /// The connection is of no use anymore. Whether the request was carried out is unknown.
    Lost(anyhow::Error),
}

impl CallError {
    pub(crate) fn refused(code: &str, message: &str) -> Self {
        Self::Refused {
            code: code.into(),
            message: message.into(),
        }
    }
}

impl From<anyhow::Error> for CallError {
    fn from(error: anyhow::Error) -> Self {
        Self::Lost(error)
    }
}

impl From<CallError> for anyhow::Error {
    fn from(error: CallError) -> Self {
        match error {
            CallError::Refused { code, message } => anyhow!("{code}: {message}"),
            CallError::Lost(error) => error,
        }
    }
}

pub(crate) struct Connection {
    reader: BufReader<UnixStream>,
    last_id: u32,
    unnamed: Option<String>,
}

impl Connection {
    /// Agrees on version 2 over `stream`, which must lead to `environment`, as an agent that
    /// calls itself `name`.
    pub(crate) fn open(
        stream: UnixStream,
        environment: &str,
        name: Option<&str>,
    ) -> Result<Self, CallError> {
        stream
            .set_write_timeout(Some(crate::TIMEOUT))
            .context("cannot set up the agent connection")?;
        let mut connection = Self {
            reader: BufReader::new(stream),
            last_id: 0,
            unnamed: None,
        };
        let hello = object([("op", "hello".into()), ("version", 2.into())]);
        let mut named = hello.clone();
        if let Some(name) = name {
            named["name"] = name.into();
        }
        let reply = match connection.call(named, crate::TIMEOUT) {
            // The name is no good, or this kokeWM is one that knows no names.
            Err(CallError::Refused { code, message })
                if name.is_some() && code == "invalid_request" =>
            {
                connection.unnamed = Some(message);
                connection.call(hello, crate::TIMEOUT)?
            }
            reply => reply?,
        };
        if reply["version"] != 2 {
            return Err(CallError::refused(
                "unsupported",
                "this kokeWM has no version 2 of the agent protocol",
            ));
        }
        if reply["environment"] != environment {
            return Err(CallError::Refused {
                code: "unsupported".into(),
                message: format!(
                    "the socket leads to the environment {}, not {environment:?}",
                    reply["environment"]
                ),
            });
        }
        Ok(connection)
    }

    /// Why kokeWM did not take the name, if it did not.
    pub(crate) fn unnamed(&self) -> Option<&str> {
        self.unnamed.as_deref()
    }

    /// Another handle on the connection, to end it from elsewhere.
    pub(crate) fn stream(&self) -> std::io::Result<UnixStream> {
        self.reader.get_ref().try_clone()
    }

    /// Sends `request` and waits up to `patience` for its reply.
    pub(crate) fn call(&mut self, request: Value, patience: Duration) -> Result<Value, CallError> {
        let id = self.send(request)?;
        let reply = self
            .receive(patience)
            .context("the agent connection failed")?;
        if reply["id"] != id {
            return Err(anyhow!("kokeWM answered another request").into());
        }
        if reply["ok"] == true {
            return Ok(reply);
        }
        Err(refusal(&reply))
    }

    fn send(&mut self, mut request: Value) -> Result<u32, CallError> {
        self.last_id = self.last_id.checked_add(1).context("out of request IDs")?;
        request["id"] = self.last_id.into();
        let line = LineCodec::new(MAX_REQUEST - 1)
            .encode(&request)
            .map_err(|_| CallError::refused("limit", "the request is too long"))?;
        self.reader
            .get_mut()
            .write_all(&line)
            .context("the agent connection failed")?;
        Ok(self.last_id)
    }

    fn receive(&mut self, patience: Duration) -> anyhow::Result<Value> {
        self.reader.get_ref().set_read_timeout(Some(patience))?;
        read_message(&mut self.reader, MAX_REPLY)?.context("kokeWM closed it")
    }
}

/// An object of these fields.
pub(crate) fn object<const N: usize>(fields: [(&str, Value); N]) -> Value {
    fields.into_iter().collect()
}

/// The refusal `reply` tells.
pub(crate) fn refusal(reply: &Value) -> CallError {
    CallError::refused(
        reply["code"].as_str().unwrap_or("refused"),
        reply["error"].as_str().unwrap_or("no reason given"),
    )
}

/// The next line of `input` as a value: at most `max` bytes with its end, which it must have.
/// `None` at the end of the input.
pub(crate) fn read_message(input: &mut impl BufRead, max: usize) -> anyhow::Result<Option<Value>> {
    let mut line = Vec::new();
    if input.take(max as u64).read_until(b'\n', &mut line)? == 0 {
        return Ok(None);
    }
    if !line.ends_with(b"\n") {
        bail!("oversized or incomplete agent message");
    }
    let mut codec = LineCodec::new(max - 1);
    codec.push(&line);
    Ok(Some(codec.next_value()?.context("empty agent message")?))
}
