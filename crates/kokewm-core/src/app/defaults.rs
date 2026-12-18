// SPDX-License-Identifier: GPL-3.0-or-later
//! The defaults a session copies into the user's configuration directory at its start
//! (m3-plan 3 の 35, K2), before it reads and watches the configuration: an installed
//! kokeWM's skel (`<data>/skel`), recorded in the state directory's `defaults/`.

mod schemas;

use super::dirs::Dirs;
use crate::config::CONFIG_FILE;
use crate::defaults::{Manifest, Outcome, Skel, materialize};

/// The modules of the skel every session copies before it reads its configuration.
pub(crate) const AT_START: &[&str] = &[CONFIG_FILE];
/// The skel, in the installed data directory.
const SKEL_DIR: &str = "skel";
/// The record of the copies, in the state directory.
const RECORD_DIR: &str = "defaults";
/// The package whose skel is copied (the record says it).
const PACKAGE: &str = env!("CARGO_PKG_VERSION");

/// Copies each of `modules` of the installed skel into the configuration directory, unless
/// it is there or was copied before (`defaults::materialize`), and logs what it did: INFO
/// for a copy, WARN for a module the user removed (not copied again) and for what cannot be
/// copied. Only a session with an installed layout's data, a configuration directory and a
/// state directory (for the record) copies anything: a cargo build has no data, and a
/// session given `--config-dir` alone writes no state.
pub(crate) fn copy_defaults(dirs: &Dirs, modules: &[&str]) {
    let (Some(data), Some(config), Some(state)) = (&dirs.layout.data, &dirs.config, &dirs.state)
    else {
        tracing::debug!(
            "no installed data, configuration or state directory: no defaults are copied"
        );
        return;
    };
    let record = state.join(RECORD_DIR);
    let opened = Skel::open(&data.join(SKEL_DIR), PACKAGE)
        .and_then(|skel| Ok((skel, Manifest::open(&record)?)));
    let (skel, mut manifest) = match opened {
        Ok(opened) => opened,
        Err(error) => {
            tracing::warn!(%error, "the defaults are not copied");
            return;
        }
    };
    for module in modules {
        match materialize(&skel, config, module, &mut manifest) {
            Ok(Outcome::Copied) => tracing::info!(
                module,
                dir = %config.display(),
                sdk_api = skel.sdk_api(),
                "copied a default"
            ),
            Ok(Outcome::Present) => {}
            Ok(Outcome::Declined) => tracing::warn!(
                module,
                dir = %config.display(),
                record = %record.display(),
                "a default the user removed is not copied again"
            ),
            Err(error) => tracing::warn!(module, %error, "a default is not copied"),
        }
    }
    if modules.contains(&CONFIG_FILE) {
        schemas::install(config);
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::symlink;
    use std::path::{Path, PathBuf};

    use tracing::Level;

    use super::{AT_START, copy_defaults};
    use crate::app::config::ConfigCheck;
    use crate::app::dirs::{Dirs, InstallLayout};
    use crate::app::policy_host::SOURCE_DIR;
    use crate::app::profiles::{Profiles, file};
    use crate::config::{CONFIG_FILE, Config, load};
    use crate::output::configure::DesiredOutputs;
    use crate::testkit::log_capture::capture;

    /// The repository's `data/`, laid out as an installed kokeWM's data directory.
    fn repository_data() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data")
    }

    fn dirs(root: &Path, data: Option<PathBuf>, state: bool) -> Dirs {
        Dirs {
            config: Some(root.join("config/kokewm")),
            state: state.then(|| root.join("state/kokewm")),
            layout: InstallLayout::new(data, None),
            ..Dirs::default()
        }
    }

    /// An installed session copies the skel's `config.toml` (the repository's, whose
    /// settings are the defaults) once, and says so; then leaves it alone; and once the
    /// user removed it, says it is not copied again.
    #[test]
    fn an_installed_session_copies_the_configuration_once() {
        let root = tempfile::tempdir().expect("a directory");
        let dirs = dirs(root.path(), Some(repository_data()), true);
        let config = root.path().join("config/kokewm");

        let ((), log) = capture(|| copy_defaults(&dirs, AT_START));

        assert!(log.at_or_above(Level::WARN).is_empty(), "{log:?}");
        assert_eq!(log.lines("copied a default").len(), 1, "{log:?}");
        assert_eq!(
            load(&config).expect("readable"),
            Some(Config::default()),
            "the copy is the defaults"
        );
        assert!(
            root.path()
                .join("state/kokewm/defaults/manifest.toml")
                .is_file()
        );

        fs::write(config.join(CONFIG_FILE), "# mine\n").expect("the user's change");
        let ((), log) = capture(|| copy_defaults(&dirs, AT_START));
        assert!(log.at_or_above(Level::INFO).is_empty(), "{log:?}");
        assert_eq!(
            fs::read_to_string(config.join(CONFIG_FILE)).expect("kept"),
            "# mine\n"
        );

        fs::remove_file(config.join(CONFIG_FILE)).expect("the user removes it");
        let ((), log) = capture(|| copy_defaults(&dirs, AT_START));
        assert_eq!(
            log.lines("a default the user removed is not copied again")
                .len(),
            1,
            "{log:?}"
        );
        assert!(!config.join(CONFIG_FILE).exists());
    }

    fn assert_local_schema(config: &Path, name: &str) {
        let relative = format!("./schemas/{name}.schema.json");
        let toml = fs::read_to_string(config.join(format!("{name}.toml"))).unwrap();
        assert!(toml.starts_with(&format!("#:schema {relative}\n\n")));
        assert_eq!(
            fs::read(config.join(&relative)).unwrap(),
            fs::read(repository_data().join(relative)).unwrap()
        );
    }

    #[test]
    fn the_first_configuration_and_saved_outputs_use_local_schemas() {
        let root = tempfile::tempdir().unwrap();
        let dirs = dirs(root.path(), Some(repository_data()), true);
        let config = dirs.config.as_ref().unwrap();
        copy_defaults(&dirs, AT_START);
        assert_local_schema(config, "config");

        assert!(file::write_first(config, &[], &DesiredOutputs::default()).unwrap());
        assert_local_schema(config, "outputs");
        file::save(config, &Profiles::default()).unwrap();
        assert_local_schema(config, "outputs");
    }

    #[test]
    fn only_session_start_adds_schemas_beside_existing_configuration() {
        let root = tempfile::tempdir().unwrap();
        let dirs = dirs(root.path(), Some(repository_data()), true);
        let config = dirs.config.as_ref().unwrap();
        fs::create_dir_all(config).unwrap();
        for name in [CONFIG_FILE, file::FILE_NAME] {
            fs::write(config.join(name), "# mine\n").unwrap();
        }
        let check = ConfigCheck::new(Some(config.clone()));
        assert_eq!(check.run(&mut Vec::new(), &mut Vec::new()), 0);
        assert!(!config.join("schemas").exists());
        assert!(!dirs.state.as_ref().unwrap().exists());

        copy_defaults(&dirs, AT_START);
        for name in ["config", "outputs"] {
            assert_eq!(
                fs::read_to_string(config.join(format!("{name}.toml"))).unwrap(),
                "# mine\n"
            );
            let path = format!("schemas/{name}.schema.json");
            assert_eq!(
                fs::read(config.join(&path)).unwrap(),
                fs::read(repository_data().join(path)).unwrap()
            );
        }
    }

    #[test]
    fn schemas_follow_the_config_directory_and_its_ancestors() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().join("home");
        let actual = root.path().join("var/home");
        let dotfiles = root.path().join("dotfiles");
        fs::create_dir_all(actual.join("config")).unwrap();
        fs::create_dir(&dotfiles).unwrap();
        symlink(&actual, &home).unwrap();
        symlink(&dotfiles, actual.join("config/kokewm")).unwrap();

        let dirs = dirs(&home, Some(repository_data()), true);
        copy_defaults(&dirs, AT_START);
        assert_local_schema(&dotfiles, "config");
        assert!(dotfiles.join("schemas/outputs.schema.json").is_file());
    }

    #[test]
    fn schema_delivery_preserves_user_files_and_links_under_config() {
        let root = tempfile::tempdir().unwrap();
        let dirs = dirs(root.path(), Some(repository_data()), true);
        let config = dirs.config.as_ref().unwrap();
        let schemas = config.join("schemas");
        let outside = root.path().join("outside");
        fs::create_dir_all(config).unwrap();
        fs::create_dir(&outside).unwrap();
        symlink(&outside, &schemas).unwrap();
        let ((), log) = capture(|| copy_defaults(&dirs, AT_START));
        assert!(log.at_or_above(Level::WARN).is_empty(), "{log:?}");
        assert!(schemas.is_symlink());
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);

        fs::remove_file(&schemas).unwrap();
        fs::create_dir(&schemas).unwrap();
        let link = schemas.join("config.schema.json");
        let outputs = schemas.join("outputs.schema.json");
        symlink(outside.join("missing"), &link).unwrap();
        copy_defaults(&dirs, AT_START);
        assert!(link.is_symlink());
        assert!(!outside.join("missing").exists());
        assert!(outputs.is_file());

        fs::remove_file(&link).unwrap();
        fs::remove_file(&outputs).unwrap();
        fs::write(&outputs, "mine").unwrap();
        copy_defaults(&dirs, AT_START);
        assert_local_schema(config, "config");
        assert_eq!(fs::read_to_string(outputs).unwrap(), "mine");
    }

    /// H5: a session whose policy host builds the source copies the skel's `policy/` (the
    /// default policy and the IDE's project) once, after `config.toml`, in the same record.
    #[test]
    fn an_installed_session_copies_the_policy_source_once() {
        let root = tempfile::tempdir().expect("a directory");
        let dirs = dirs(root.path(), Some(repository_data()), true);
        let policy = root.path().join("config/kokewm/policy");

        let ((), log) = capture(|| {
            copy_defaults(&dirs, AT_START);
            copy_defaults(&dirs, &[SOURCE_DIR]);
        });

        assert!(log.at_or_above(Level::WARN).is_empty(), "{log:?}");
        assert_eq!(log.lines("copied a default").len(), 2, "{log:?}");
        for file in ["Default.cs", "Policy.csproj"] {
            assert_eq!(
                fs::read(policy.join(file)).expect(file),
                fs::read(repository_data().join("skel/policy").join(file)).expect(file)
            );
        }
        let manifest = fs::read_to_string(root.path().join("state/kokewm/defaults/manifest.toml"))
            .expect("the record");
        assert!(manifest.contains("[module.\"config.toml\"]"), "{manifest}");
        assert!(manifest.contains("[module.policy]"), "{manifest}");

        let ((), log) = capture(|| copy_defaults(&dirs, &[SOURCE_DIR]));
        assert!(log.at_or_above(Level::INFO).is_empty(), "{log:?}");
    }

    /// Without the installed data (a cargo build) or a state directory to record in
    /// (`--config-dir` alone: the tests, the sessions of their own), nothing is copied
    /// and no directory is made.
    #[test]
    fn without_the_data_or_a_record_nothing_is_copied() {
        let root = tempfile::tempdir().expect("a directory");
        for dirs in [
            dirs(root.path(), None, true),
            dirs(root.path(), Some(repository_data()), false),
        ] {
            let ((), log) = capture(|| copy_defaults(&dirs, AT_START));
            assert!(log.at_or_above(Level::WARN).is_empty(), "{log:?}");
        }
        assert!(
            fs::read_dir(root.path())
                .expect("the root")
                .next()
                .is_none(),
            "nothing is made"
        );
    }

    /// A skel that cannot be used, or a module that cannot be copied, is a warning: the
    /// session goes on with what it has.
    #[test]
    fn what_cannot_be_copied_is_a_warning() {
        let root = tempfile::tempdir().expect("a directory");
        let data = root.path().join("data");
        fs::create_dir_all(data.join("skel")).expect("a skel without skel.toml");
        let ((), log) =
            capture(|| copy_defaults(&dirs(root.path(), Some(data.clone()), true), AT_START));
        assert_eq!(log.lines("the defaults are not copied").len(), 1, "{log:?}");

        fs::write(data.join("skel/skel.toml"), "sdk_api = 1\n").expect("skel.toml");
        let ((), log) = capture(|| copy_defaults(&dirs(root.path(), Some(data), true), AT_START));
        assert_eq!(log.lines("a default is not copied").len(), 1, "{log:?}");
        assert!(!root.path().join("config/kokewm").join(CONFIG_FILE).exists());
    }
}
