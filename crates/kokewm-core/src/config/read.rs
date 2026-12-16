// SPDX-License-Identifier: GPL-3.0-or-later
//! Reads a TOML table field by field into typed values, collecting a problem, by key path,
//! for every value that cannot be used and for every key nothing asked for (serde stops at
//! the first error; the configuration reports them all).

use std::collections::BTreeSet;
use std::fmt::Display;
use std::ops::RangeInclusive;

use toml::{Table, Value};

use super::Problem;

/// One table of the configuration while it is read: its path, the keys read so far, and
/// the problems found in it and in the tables read through it.
pub(super) struct Section<'a> {
    path: String,
    /// `None` when absent or not a table (that problem is its parent's).
    table: Option<&'a Table>,
    read: BTreeSet<&'a str>,
    problems: Vec<Problem>,
}

impl<'a> Section<'a> {
    /// The whole file.
    pub(super) fn root(table: &'a Table) -> Self {
        Self::new(String::new(), Some(table))
    }

    fn new(path: String, table: Option<&'a Table>) -> Self {
        Self {
            path,
            table,
            read: BTreeSet::new(),
            problems: Vec::new(),
        }
    }

    /// Records a problem at `key` of this table.
    pub(super) fn problem_at(&mut self, key: &str, message: impl Into<String>) {
        let path = self.path_of(key);
        self.problems.push(Problem {
            path,
            message: message.into(),
        });
    }

    /// Records a problem with this table as a whole.
    pub(super) fn problem(&mut self, message: impl Into<String>) {
        self.problems.push(Problem {
            path: self.path.clone(),
            message: message.into(),
        });
    }

    /// The number of problems found so far.
    pub(super) fn problem_count(&self) -> usize {
        self.problems.len()
    }

    /// Whether this table has `key` (read or not).
    pub(super) fn has(&self, key: &str) -> bool {
        self.table.is_some_and(|table| table.contains_key(key))
    }

    /// The value of `key` read by `read`; `None` if it is absent, or cannot be read (a
    /// problem then).
    pub(super) fn get<T>(
        &mut self,
        key: &str,
        read: impl FnOnce(&'a Value) -> Result<T, String>,
    ) -> Option<T> {
        let value = self.value(key)?;
        read(value).map_err(|e| self.problem_at(key, e)).ok()
    }

    /// The table at `key` read by `read`; an absent table is read as an empty one.
    pub(super) fn section<T>(&mut self, key: &str, read: impl FnOnce(&mut Section<'a>) -> T) -> T {
        let table = match self.value(key) {
            None => None,
            Some(Value::Table(table)) => Some(table),
            Some(other) => {
                self.problem_at(key, expected("a table", other));
                None
            }
        };
        self.child(self.path_of(key), table, read)
    }

    /// The array of tables at `key`, each read by `read` (none if absent).
    pub(super) fn tables<T>(
        &mut self,
        key: &str,
        mut read: impl FnMut(&mut Section<'a>) -> T,
    ) -> Vec<T> {
        let items = match self.value(key) {
            None => return Vec::new(),
            Some(Value::Array(items)) => items,
            Some(other) => {
                self.problem_at(key, expected("an array of tables", other));
                return Vec::new();
            }
        };
        let path = self.path_of(key);
        let mut read_items = Vec::with_capacity(items.len());
        for (i, item) in items.iter().enumerate() {
            let at = format!("{path}[{i}]");
            match item {
                Value::Table(table) => read_items.push(self.child(at, Some(table), &mut read)),
                other => self.problems.push(Problem {
                    path: at,
                    message: expected("a table", other),
                }),
            }
        }
        read_items
    }

    /// Reads `table`, the value of this table's `key`, by `read`.
    pub(super) fn table_at<T>(
        &mut self,
        key: &str,
        table: &'a Table,
        read: impl FnOnce(&mut Section<'a>) -> T,
    ) -> T {
        self.child(self.path_of(key), Some(table), read)
    }

    /// The keys not read yet, with their values; they count as read now.
    pub(super) fn rest(&mut self) -> Vec<(&'a str, &'a Value)> {
        let Some(table) = self.table else {
            return Vec::new();
        };
        let rest: Vec<(&'a str, &'a Value)> = table
            .iter()
            .map(|(key, value)| (key.as_str(), value))
            .filter(|(key, _)| !self.read.contains(key))
            .collect();
        self.read.extend(rest.iter().map(|(key, _)| *key));
        rest
    }

    /// The problems found, with one for each key that was not read.
    pub(super) fn finish(mut self) -> Vec<Problem> {
        if let Some(table) = self.table {
            for key in table.keys() {
                if !self.read.contains(key.as_str()) {
                    self.problem_at(key, "unknown key");
                }
            }
        }
        self.problems
    }

    fn value(&mut self, key: &str) -> Option<&'a Value> {
        let (key, value) = self.table?.get_key_value(key)?;
        self.read.insert(key.as_str());
        Some(value)
    }

    fn child<T>(
        &mut self,
        path: String,
        table: Option<&'a Table>,
        read: impl FnOnce(&mut Section<'a>) -> T,
    ) -> T {
        let mut child = Section::new(path, table);
        let value = read(&mut child);
        self.problems.extend(child.finish());
        value
    }

    fn path_of(&self, key: &str) -> String {
        let key = if !key.is_empty()
            && key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            key.to_owned()
        } else {
            format!("{key:?}")
        };
        if self.path.is_empty() {
            key
        } else {
            format!("{}.{key}", self.path)
        }
    }
}

/// A boolean.
pub(super) fn boolean(value: &Value) -> Result<bool, String> {
    value.as_bool().ok_or_else(|| expected("a boolean", value))
}

/// A string without NUL (which no C string, xkb name or argument can hold).
pub(super) fn text(value: &Value) -> Result<String, String> {
    let s = value.as_str().ok_or_else(|| expected("a string", value))?;
    if s.contains('\0') {
        return Err("a NUL character cannot be used".into());
    }
    Ok(s.to_owned())
}

/// One of the words of `choices`.
pub(super) fn word<T: Clone>(
    choices: &'static [(&'static str, T)],
) -> impl Fn(&Value) -> Result<T, String> {
    move |value| {
        let s = value.as_str().ok_or_else(|| expected("a string", value))?;
        choices
            .iter()
            .find(|(name, _)| *name == s)
            .map(|(_, choice)| choice.clone())
            .ok_or_else(|| {
                let names: Vec<String> = choices
                    .iter()
                    .map(|(name, _)| format!("{name:?}"))
                    .collect();
                format!("{s:?} is not one of {}", names.join(", "))
            })
    }
}

/// An integer in `range`.
pub(super) fn integer<T>(range: RangeInclusive<T>) -> impl Fn(&Value) -> Result<T, String>
where
    T: TryFrom<i64> + PartialOrd + Display + Copy,
{
    move |value| {
        let n = value
            .as_integer()
            .ok_or_else(|| expected("an integer", value))?;
        T::try_from(n)
            .ok()
            .filter(|n| range.contains(n))
            .ok_or_else(|| out_of_range(n, &range))
    }
}

/// A number (an integer or a float) in `range`.
pub(super) fn number(range: RangeInclusive<f64>) -> impl Fn(&Value) -> Result<f64, String> {
    move |value| {
        let n = match value {
            Value::Float(n) => *n,
            #[expect(
                clippy::cast_precision_loss,
                reason = "an integer far out of the range stays out of it"
            )]
            Value::Integer(n) => *n as f64,
            other => return Err(expected("a number", other)),
        };
        if range.contains(&n) {
            Ok(n)
        } else {
            Err(out_of_range(n, &range))
        }
    }
}

/// A command: an argument vector of strings, with a non-empty program.
pub(super) fn command(value: &Value) -> Result<Vec<String>, String> {
    let items = value
        .as_array()
        .ok_or_else(|| expected("an array of strings", value))?;
    let argv: Vec<String> = items
        .iter()
        .map(|item| text(item).map_err(|e| format!("an argument: {e}")))
        .collect::<Result<_, _>>()?;
    match argv.first() {
        None => Err("the command is empty".into()),
        Some(program) if program.is_empty() => Err("the program is an empty string".into()),
        Some(_) => Ok(argv),
    }
}

/// "expected `what`, found a string".
pub(super) fn expected(what: &str, found: &Value) -> String {
    let kind = found.type_str();
    let article = if kind.starts_with(['a', 'e', 'i', 'o', 'u']) {
        "an"
    } else {
        "a"
    };
    format!("expected {what}, found {article} {kind}")
}

fn out_of_range<N: Display, T: Display>(n: N, range: &RangeInclusive<T>) -> String {
    format!("{n} is out of range ({} to {})", range.start(), range.end())
}
