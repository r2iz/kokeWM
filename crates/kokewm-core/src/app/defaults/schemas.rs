// SPDX-License-Identifier: GPL-3.0-or-later
//! Offline editor schemas for the installed session.

use std::fs::File;
use std::io::{self, Read as _, Write as _};
use std::path::Path;

use rustix::fs::{
    AtFlags, CWD, Mode, OFlags, RenameFlags, XattrFlags, fgetxattr, fsetxattr, mkdirat, openat,
    renameat_with, unlinkat,
};
use rustix::io::Errno;
use sha2::{Digest as _, Sha256};

const SCHEMAS: &[(&str, &str)] = &[
    (
        "config.schema.json",
        include_str!("../../../../../data/schemas/config.schema.json"),
    ),
    (
        "outputs.schema.json",
        include_str!("../../../../../data/schemas/outputs.schema.json"),
    ),
];
const CHECKSUM: &str = "user.kokewm.schema-sha256";
const MAX_OLD_SIZE: usize = 1 << 20;

pub(super) fn install(config: &Path) {
    let dir = match schema_dir(config) {
        Ok(dir) => dir,
        Err(Errno::NOTDIR | Errno::LOOP) => {
            tracing::debug!(dir = %config.display(), "leaving the schemas entry alone");
            return;
        }
        Err(error) => {
            tracing::warn!(dir = %config.display(), %error, "cannot open the editor schema directory");
            return;
        }
    };
    for &(name, schema) in SCHEMAS {
        if let Err(error) = deliver(&dir, name, schema) {
            tracing::warn!(dir = %config.join("schemas").display(), name, %error, "cannot install an editor schema");
        }
    }
}

fn schema_dir(config: &Path) -> rustix::io::Result<File> {
    // The configuration directory can be a link into dotfiles, like any skel destination.
    let flags = OFlags::DIRECTORY | OFlags::CLOEXEC;
    let config = openat(CWD, config, flags, Mode::empty())?;
    match mkdirat(&config, "schemas", Mode::RWXU) {
        Ok(()) | Err(Errno::EXIST) => {}
        Err(e) => return Err(e),
    }
    Ok(openat(config, "schemas", flags | OFlags::NOFOLLOW, Mode::empty())?.into())
}

/// An editor copy is managed only while its bytes match the checksum we left on it.
fn managed_digest(dir: &File, name: &str) -> io::Result<Option<[u8; 32]>> {
    let read = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
    let file = match openat(dir, name, read, Mode::empty()) {
        Ok(fd) => File::from(fd),
        Err(Errno::LOOP) => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let mut stored = [0; 32];
    if !file.metadata()?.is_file()
        || fgetxattr(&file, CHECKSUM, &mut stored[..]) != Ok(stored.len())
    {
        return Ok(None);
    }
    let mut bytes = Vec::new();
    file.take(MAX_OLD_SIZE as u64 + 1).read_to_end(&mut bytes)?;
    let unchanged = bytes.len() <= MAX_OLD_SIZE && Sha256::digest(bytes).as_slice() == stored;
    Ok(unchanged.then_some(stored))
}

fn new_copy(dir: &File, name: &str) -> io::Result<(String, File)> {
    let create =
        OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC | OFlags::NOFOLLOW;
    let pid = std::process::id();
    for n in 0..64 {
        let tmp = format!(".{name}.{pid}-{n}");
        match openat(dir, &tmp, create, Mode::RUSR | Mode::WUSR) {
            Ok(fd) => return Ok((tmp, File::from(fd))),
            Err(Errno::EXIST) => continue,
            Err(e) => return Err(e.into()),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "no free temporary schema name",
    ))
}

fn deliver(dir: &File, name: &str, schema: &str) -> io::Result<()> {
    let digest: [u8; 32] = Sha256::digest(schema.as_bytes()).into();
    let (placement, previous) = match managed_digest(dir, name) {
        Ok(Some(old)) if old != digest => (RenameFlags::EXCHANGE, Some(old)),
        Ok(_) => return Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => (RenameFlags::NOREPLACE, None),
        Err(e) => return Err(e),
    };
    let (tmp, mut file) = new_copy(dir, name)?;
    let written = file.write_all(schema.as_bytes()).and_then(|()| {
        if let Err(error) = fsetxattr(&file, CHECKSUM, &digest, XattrFlags::CREATE) {
            tracing::debug!(name, %error, "cannot mark the schema for automatic updates");
        }
        file.sync_all()?;
        renameat_with(dir, &tmp, dir, name, placement).map_err(Into::into)
    });
    if let Err(error) = written {
        if let Err(cleanup) = unlinkat(dir, &tmp, AtFlags::empty()) {
            tracing::warn!(tmp, %cleanup, "cannot remove a temporary schema");
        }
        return Err(error);
    }
    if let Some(old) = previous {
        finish_upgrade(dir, name, &tmp, old, digest)?;
    }
    dir.sync_all()
}

/// An editor could have saved just before either exchange. Never discard such a save.
fn finish_upgrade(
    dir: &File,
    name: &str,
    tmp: &str,
    old: [u8; 32],
    new: [u8; 32],
) -> io::Result<()> {
    if managed_digest(dir, tmp).ok().flatten() != Some(old) {
        if managed_digest(dir, name).ok().flatten() != Some(new) {
            return Err(io::Error::other(format!(
                "the displaced schema is kept as {tmp}"
            )));
        }
        renameat_with(dir, tmp, dir, name, RenameFlags::EXCHANGE)
            .map_err(|e| io::Error::other(format!("the displaced schema is kept as {tmp}: {e}")))?;
        if managed_digest(dir, tmp).ok().flatten() != Some(new) {
            return Err(io::Error::other(format!("another schema is kept as {tmp}")));
        }
    }
    Ok(unlinkat(dir, tmp, AtFlags::empty())?)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::{MetadataExt as _, symlink};

    use sha2::{Digest as _, Sha256};

    use super::{CHECKSUM, Errno, deliver, fgetxattr, finish_upgrade, schema_dir};

    #[test]
    fn a_crashed_copy_or_link_at_a_temporary_name_is_left_alone() {
        let config = tempfile::tempdir().unwrap();
        let dir = schema_dir(config.path()).unwrap();
        let schemas = config.path().join("schemas");
        let pid = std::process::id();
        let stale = schemas.join(format!(".config.schema.json.{pid}-0"));
        let link = schemas.join(format!(".config.schema.json.{pid}-1"));
        fs::write(&stale, "preserve").unwrap();
        symlink(&stale, &link).unwrap();
        deliver(&dir, "config.schema.json", "fresh").unwrap();
        assert_eq!(fs::read_to_string(stale).unwrap(), "preserve");
        assert!(link.is_symlink());
        assert_eq!(
            fs::read_to_string(schemas.join("config.schema.json")).unwrap(),
            "fresh"
        );
        assert_eq!(fs::read_dir(schemas).unwrap().count(), 3);
    }

    #[test]
    fn a_displaced_edit_is_restored_or_its_recovery_name_reported() {
        let config = tempfile::tempdir().unwrap();
        let dir = schema_dir(config.path()).unwrap();
        let schemas = config.path().join("schemas");
        let name = "config.schema.json";
        let tmp = ".displaced";
        let old = Sha256::digest(b"old").into();
        let new = Sha256::digest(b"new").into();
        fs::write(schemas.join(tmp), "mine").unwrap();
        deliver(&dir, name, "new").unwrap();
        let marker = fgetxattr(
            fs::File::open(schemas.join(name)).unwrap(),
            CHECKSUM,
            &mut [0; 32],
        );
        let result = finish_upgrade(&dir, name, tmp, old, new);
        if marker == Err(Errno::NOTSUP) {
            assert!(result.unwrap_err().to_string().contains(tmp));
            assert_eq!(fs::read_to_string(schemas.join(tmp)).unwrap(), "mine");
        } else {
            result.unwrap();
            assert_eq!(fs::read_to_string(schemas.join(name)).unwrap(), "mine");
            assert!(!schemas.join(tmp).exists());
        }

        fs::write(schemas.join(tmp), "first edit").unwrap();
        fs::write(schemas.join(name), "another edit").unwrap();
        let error = finish_upgrade(&dir, name, tmp, old, new).unwrap_err();
        assert!(error.to_string().contains(tmp));
        assert_eq!(
            fs::read_to_string(schemas.join(name)).unwrap(),
            "another edit"
        );
        assert_eq!(fs::read_to_string(schemas.join(tmp)).unwrap(), "first edit");

        fs::remove_file(schemas.join(name)).unwrap();
        let error = finish_upgrade(&dir, name, tmp, old, new).unwrap_err();
        assert!(error.to_string().contains(tmp));
        assert_eq!(fs::read_to_string(schemas.join(tmp)).unwrap(), "first edit");
    }

    #[test]
    fn only_unchanged_copies_follow_upgrades() {
        let config = tempfile::tempdir().unwrap();
        let dir = schema_dir(config.path()).unwrap();
        let name = "config.schema.json";
        let path = config.path().join("schemas").join(name);
        deliver(&dir, name, "first").unwrap();
        let original = fs::metadata(&path).unwrap().ino();
        deliver(&dir, name, "first").unwrap();
        assert_eq!(fs::metadata(&path).unwrap().ino(), original);

        let marker = fgetxattr(fs::File::open(&path).unwrap(), CHECKSUM, &mut [0; 32]);
        deliver(&dir, name, "second").unwrap();
        if marker == Err(Errno::NOTSUP) {
            assert_eq!(fs::read_to_string(&path).unwrap(), "first");
            return;
        }
        assert_eq!(fs::read_to_string(&path).unwrap(), "second");
        fs::write(&path, "edited").unwrap();
        deliver(&dir, name, "third").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "edited");
    }
}
