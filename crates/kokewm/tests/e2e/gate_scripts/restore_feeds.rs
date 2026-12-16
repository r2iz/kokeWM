// SPDX-License-Identifier: GPL-3.0-or-later
//! The restores of the C# gate (`check-cs.sh`), of the older stages' builds
//! (`tier3-subject.sh`, `tier4-subject.sh`) and of a package's build (`stage.sh`'s
//! `stage_restore`) take their NuGet feeds from their `nuget.config` and command lines alone,
//! as the installer's and `policy-host.sh`'s do (J-12031): none of them sees a variable of the
//! caller's through which MSBuild or NuGet would take a feed or a fallback folder of its own
//! (W8-R4#8, W9#5).
//!
//! Each script runs in a [`GateRepo`] with a stand-in `dotnet` that notes the feed
//! variables it sees and fails, so that the script stops at its restore.

use std::fs;

use super::{GateRepo, TIER3_SUBJECT, TIER4_SUBJECT, write_executable};

/// The variables through which a restore would take NuGet feeds or fallback folders of the
/// caller's, as a caller could set them: MSBuild's properties (read from the environment), in
/// other cases too (their names ignore case; `RESTOREADDITIONALPROJECTSOURCES` is the one
/// with an `I`, which a Turkish locale's case folding would miss), and NuGet's own
/// `NUGET_FALLBACK_PACKAGES` (W8-R4#8, W9#5).
const FEED_VARS: [&str; 9] = [
    "RestoreSources",
    "RESTORESOURCES",
    "RestoreAdditionalProjectSources",
    "RESTOREADDITIONALPROJECTSOURCES",
    "RestoreFallbackFolders",
    "RestoreAdditionalProjectFallbackFolders",
    "RESTOREADDITIONALPROJECTFALLBACKFOLDERS",
    "restoreAdditionalProjectFallbackFoldersExcludes",
    "NUGET_FALLBACK_PACKAGES",
];

/// Puts first in `repo`'s `PATH` a `dotnet` that notes each call in `dotnet-calls`
/// (`ARGS|packages=DIR|feeds=NAMES`: `NUGET_PACKAGES`, `unset` without one, and the
/// [`FEED_VARS`] it sees) and fails.
fn noting_dotnet(repo: &GateRepo) {
    write_executable(
        &repo.bin.join("dotnet"),
        &format!(
            "#!/bin/bash\n\
             feeds=$({{ compgen -e | grep -i -x -E \
             'restore(sources|additionalprojectsources|fallbackfolders|additionalprojectfallbackfolders(excludes)?)'; \
             compgen -e | grep -x NUGET_FALLBACK_PACKAGES; }} | sort | paste -s -d, -)\n\
             echo \"$*|packages=${{NUGET_PACKAGES-unset}}|feeds=$feeds\" >>'{}'\n\
             exit 1\n",
            repo.artifacts.path("dotnet-calls").display()
        ),
    );
}

/// The calls of [`noting_dotnet`]'s `dotnet`, in order.
fn dotnet_calls(repo: &GateRepo) -> Vec<String> {
    fs::read_to_string(repo.artifacts.path("dotnet-calls"))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// `script` run as a gate with each of [`FEED_VARS`] set, and `NUGET_PACKAGES` (where the
/// local cache is, which stays), stopped by [`noting_dotnet`]'s `dotnet`: its one call, which
/// starts with `restore`.
fn the_restore(repo: &GateRepo, script: &str, restore: &str) -> String {
    let feed = repo.artifacts.path("feed");
    let packages = repo.artifacts.path("packages");
    let mut vars: Vec<(&str, &str)> = FEED_VARS
        .iter()
        .map(|name| (*name, feed.to_str().unwrap()))
        .collect();
    vars.push(("NUGET_PACKAGES", packages.to_str().unwrap()));

    let out = repo.gate(script, &[], &vars);

    assert!(!out.status.success(), "{script}: {out:?}");
    let calls = dotnet_calls(repo);
    assert_eq!(calls.len(), 1, "{script}: {calls:?} {out:?}");
    assert!(calls[0].starts_with(restore), "{script}: {calls:?}");
    assert!(
        calls[0].contains(&format!("|packages={}|", packages.display())),
        "{script}: the caller's NUGET_PACKAGES did not reach the restore: {calls:?}"
    );
    calls[0].clone()
}

/// `check-cs.sh` (its generated code checked with a stand-in `protoc` 36 that gives the
/// committed code) restores the solution without the caller's feeds.
#[test]
fn the_csharp_gates_restore_sees_no_feeds_of_the_callers() {
    let repo = GateRepo::new(
        "gate_restore_feeds_check_cs",
        &[
            "scripts/check-cs.sh",
            "scripts/gate-env.sh",
            "scripts/policy-host.sh",
        ],
    );
    let generated = "policy/Koke.Policy.Wire/Generated";
    fs::create_dir_all(repo.root.join(generated)).unwrap();
    fs::write(
        repo.root.join(generated).join("Policy.g.cs"),
        "// generated\n",
    )
    .unwrap();
    fs::create_dir_all(repo.root.join("proto/kokewm")).unwrap();
    fs::write(
        repo.root.join("proto/kokewm/policy.proto"),
        "syntax = \"proto3\";\n",
    )
    .unwrap();
    write_executable(
        &repo.bin.join("protoc"),
        &format!(
            "#!/bin/sh\n\
             for a; do\n\
               case $a in\n\
                 --version) echo 'libprotoc 36.0'; exit 0 ;;\n\
                 --csharp_out=*) cp -R {generated}/. \"${{a#--csharp_out=}}\" ;;\n\
               esac\n\
             done\n"
        ),
    );
    noting_dotnet(&repo);

    let call = the_restore(
        &repo,
        "scripts/check-cs.sh",
        "restore policy/Koke.Policy.slnx ",
    );

    assert!(
        call.ends_with("|feeds="),
        "the restore sees feeds of the caller's: {call}"
    );
}

/// The builds of the third and fourth stages' compositors (their export given by a `git`
/// whose `archive` emits a tree of `policy/`, `data/` and `crates/koke-ir/data`; the
/// stand-in `cargo` builds nothing) restore their launcher without the caller's feeds.
#[test]
fn the_older_stages_restores_see_no_feeds_of_the_callers() {
    let git = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
        .map(|dir| dir.join("git"))
        .find(|path| path.is_file())
        .expect("git in PATH");
    let mut restores = Vec::new();
    for (stage, script) in [(3, TIER3_SUBJECT), (4, TIER4_SUBJECT)] {
        let repo = GateRepo::new(
            &format!("gate_restore_feeds_tier{stage}"),
            &[script, "scripts/policy-host.sh"],
        );
        let export = repo.artifacts.path("export");
        for (file, text) in [
            ("policy/nuget.config", "<configuration />\n"),
            (
                "policy/Koke.Policy.Launcher/Koke.Policy.Launcher.csproj",
                "<Project />\n",
            ),
            ("data/skel/skel.toml", "sdk_api = 1\n"),
            ("crates/koke-ir/data/ops.txt", "ops\n"),
        ] {
            let path = export.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        write_executable(
            &repo.bin.join("git"),
            &format!(
                "#!/bin/sh\n\
                 [ \"$1\" = archive ] && exec tar -c -C '{}' .\n\
                 exec '{}' \"$@\"\n",
                export.display(),
                git.display()
            ),
        );
        noting_dotnet(&repo);

        let call = the_restore(
            &repo,
            script,
            "restore Koke.Policy.Launcher/Koke.Policy.Launcher.csproj ",
        );
        restores.push(format!("{script}: {call}"));
    }

    assert!(
        restores.iter().all(|call| call.ends_with("|feeds=")),
        "a restore sees feeds of the caller's: {restores:#?}"
    );
}

/// `stage.sh`'s online restore (`stage_restore`, a package's `prepare()`) restores the
/// launcher without the caller's feeds, and leaves the caller's variables as they were.
#[test]
fn the_staged_hosts_online_restore_sees_no_feeds_of_the_callers() {
    let repo = GateRepo::new(
        "gate_restore_feeds_stage_restore",
        &["scripts/stage.sh", "scripts/policy-host.sh"],
    );
    noting_dotnet(&repo);
    let feed = repo.artifacts.path("feed");
    let mut env: Vec<(&str, &str)> = FEED_VARS
        .iter()
        .map(|name| (*name, feed.to_str().unwrap()))
        .collect();
    env.push(("STAND_INS", repo.bin.to_str().unwrap()));

    let out = super::sourced_in(
        &repo.root,
        "scripts/stage.sh",
        "PATH=\"$STAND_INS:$PATH\" stage_restore\necho \"status=$?\"\n\
         echo \"after=${RestoreSources-unset}\"",
        &env,
    );

    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("status=1\n"), "{out:?}");
    assert!(
        text.contains(&format!("after={}\n", feed.display())),
        "{out:?}"
    );
    let calls = dotnet_calls(&repo);
    assert_eq!(calls.len(), 1, "{calls:?} {out:?}");
    assert!(
        calls[0].starts_with("restore policy/Koke.Policy.Launcher/Koke.Policy.Launcher.csproj "),
        "{calls:?}"
    );
    assert!(calls[0].ends_with("|feeds="), "{calls:?}");
}
