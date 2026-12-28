// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

#[test]
fn recovery_reaches_siblings_and_explains_nonfinite_floats() {
    let text = r#"
        scanout = 5
        [input.keyboard.repeat]
        delay_ms = 600.0
        rate_hz = 25.0
        [input.pointer]
        accel_speed = nan
        [ime]
        command = [""]
        typo = true
    "#;
    let Err(ConfigError::Invalid(problems)) = parse(text) else {
        panic!()
    };
    assert_eq!(
        problems.iter().map(|p| p.path.as_str()).collect::<Vec<_>>(),
        [
            "ime.command",
            "ime.typo",
            "input.keyboard.repeat.delay_ms",
            "input.keyboard.repeat.rate_hz",
            "input.pointer.accel_speed",
            "scanout"
        ],
        "{problems:?}"
    );
    assert_eq!(problems[4].message, "expected a finite number");
    assert_eq!(problems[5].message, "expected a table, found an integer");
}

#[test]
fn fallback_errors_are_single_lines_and_use_toml_type_names() {
    let text = "scanout = 2020-10-10\n[cursor]\ntheme = 2020-10-10\n[power]\ndpms_timeout = 3.0";
    let Err(error @ ConfigError::Invalid(_)) = parse(text) else {
        panic!()
    };
    let lines = error.lines();
    assert_eq!(lines.len(), 3);
    assert!(lines.iter().all(|line| !line.contains('\n')), "{lines:?}");
    assert_eq!(
        lines[0],
        "cursor.theme: expected a string, found a datetime"
    );
    assert!(lines[1].starts_with("power.dpms_timeout: "));
    assert_eq!(lines[2], "scanout: expected a table, found a datetime");
}

#[test]
fn independent_errors_at_the_same_depth_survive_recovery() {
    for (text, paths) in [
        (
            "[input.keyboard.repeat]\ndelay_ms = 600.0\nrate_hz = 5000",
            vec![
                "input.keyboard.repeat.delay_ms",
                "input.keyboard.repeat.rate_hz",
            ],
        ),
        (
            "[cursor]\nsize = 'big'\ntheme = 'a/b'",
            vec!["cursor.size", "cursor.theme"],
        ),
        (
            "[animations]\nopen = { effect = 'slide', duration_ms = 125, curve = 'linar' }",
            vec!["animations.open.curve", "animations.open.effect"],
        ),
    ] {
        let Err(ConfigError::Invalid(problems)) = parse(text) else {
            panic!("{text}")
        };
        assert_eq!(
            problems.iter().map(|p| p.path.as_str()).collect::<Vec<_>>(),
            paths,
            "{text}: {problems:?}"
        );
    }
}

#[test]
fn all_numeric_options_reject_nonfinite_values() {
    for (section, key) in [
        ("input.pointer", "accel_speed"),
        ("input.touchpad", "accel_speed"),
        ("outputs", "hdr_max_refresh_hz"),
        ("effects.zoom", "speed"),
        ("effects.client_blur", "radius"),
        ("vrr", "limiter_headroom_hz"),
    ] {
        for number in ["nan", "inf", "-inf"] {
            let text = format!("[{section}]\n{key} = {number}");
            assert!(
                matches!(parse(&text), Err(ConfigError::Invalid(_))),
                "{text}"
            );
        }
    }
    for setting in [
        "pointer = { accel_speed = nan }",
        "touchpad = { accel_speed = inf }",
        "pointer = { accel_profile = { custom = { motion = { step = nan, points = [0, 1] } } } }",
        "touchpad = { accel_profile = { custom = { motion = { step = 1, points = [0, inf] } } } }",
        "tablet = { area = [nan, 0, 1, 1] }",
    ] {
        let text = format!("[[input.device]]\nname = 'x'\n{setting}");
        assert!(
            matches!(parse(&text), Err(ConfigError::Invalid(_))),
            "{text}"
        );
    }
}

pub(super) fn check_example(text: &str) {
    let schema =
        serde_json::from_str(include_str!("../../../../data/schemas/config.schema.json")).unwrap();
    let validator = jsonschema::validator_for(&schema).unwrap();
    let example = serde_json::to_value(text.parse::<toml::Table>().unwrap()).unwrap();
    if let Err(issue) = validator.validate(&example) {
        panic!("{}: {issue}", issue.instance_path());
    }
}

#[test]
fn policy_path_matches_the_editor_schema() {
    let schema =
        serde_json::from_str(include_str!("../../../../data/schemas/config.schema.json")).unwrap();
    let validator = jsonschema::validator_for(&schema).unwrap();
    for (path, valid) in [
        ("../my policy", true),
        (" /srv/policy ", true),
        ("\u{feff}", true),
        ("", false),
        (" \t\u{3000}", false),
        ("\u{85}", false),
        ("a\0b", false),
    ] {
        let config = serde_json::json!({ "policy": { "path": path } });
        assert_eq!(validator.is_valid(&config), valid, "{path:?}");
        assert_eq!(
            parse(&toml::to_string(&config).unwrap()).is_ok(),
            valid,
            "{path:?}"
        );
    }
}

/// Whether the editor's schema lets `text` through, and kokeWM takes it.
fn both(validator: &jsonschema::Validator, text: &str) -> (bool, bool) {
    let table: toml::Table = text.parse().unwrap_or_else(|e| panic!("{text}: {e}"));
    let document = serde_json::to_value(table).unwrap();
    (validator.is_valid(&document), parse(text).is_ok())
}

fn config_validator() -> jsonschema::Validator {
    let schema =
        serde_json::from_str(include_str!("../../../../data/schemas/config.schema.json")).unwrap();
    jsonschema::validator_for(&schema).unwrap()
}

#[test]
fn what_a_kind_of_device_takes_matches_the_editor_schema() {
    let validator = config_validator();
    let settings = [
        "pointer = { accel_speed = 0.5 }",
        "pointer = { natural_scroll = true, left_handed = true }",
        "touchpad = { tap = true }",
        "tablet = { left_handed = true }",
        "touch = { enabled = false }",
        "calibration = [0, -1, 1, 1, 0, 0]",
        "pointer = {}\ntouchpad = {}\ntablet = {}\ntouch = {}",
    ];
    for (device, takes) in [
        ("name = 'x'", [true, true, true, true, true, true, true]),
        (
            "kind = 'mouse'",
            [true, true, false, false, false, false, true],
        ),
        (
            "kind = 'touchpad'",
            [true, false, true, false, false, false, true],
        ),
        (
            "kind = 'keyboard'",
            [true, true, true, false, false, false, true],
        ),
        (
            "kind = 'tablet'",
            [false, false, false, true, false, true, true],
        ),
        (
            "kind = 'touchscreen'",
            [false, false, false, false, true, true, true],
        ),
        ("", [false; 7]),
    ] {
        for (setting, valid) in settings.iter().zip(takes) {
            let text = format!("[[input.device]]\n{device}\n{setting}");
            assert_eq!(both(&validator, &text), (valid, valid), "{text}");
        }
    }
}

#[test]
fn gestures_match_the_editor_schema() {
    let validator = config_validator();
    let sections = ["input.gestures", "input.touch.gestures"];
    for (gesture, [touchpad, screen]) in [
        ("swipe-left", [Some(3), Some(3)]),
        ("swipe-right", [Some(3), Some(3)]),
        ("swipe-up", [Some(3), Some(3)]),
        ("swipe-down", [Some(3), Some(3)]),
        ("pinch-in", [Some(2), Some(3)]),
        ("pinch-out", [Some(2), Some(3)]),
        ("hold", [Some(3), None]),
        ("tap", [None, None]),
    ] {
        for (section, least) in sections.into_iter().zip([touchpad, screen]) {
            for fingers in 0..=12 {
                for does in ["spawn = ['a']", "action = 'expo'", "action = 'cube'"] {
                    let text = format!(
                        "[[{section}.bindings]]\nfingers = {fingers}\ngesture = '{gesture}'\n{does}"
                    );
                    let valid = least.is_some_and(|least| (least..=10).contains(&fingers))
                        && (gesture, does) != ("hold", "action = 'cube'");
                    assert_eq!(both(&validator, &text), (valid, valid), "{text}");
                }
            }
        }
    }
    for (key, valid, invalid) in [
        ("distance", ["40", "2000"], ["39", "2001"]),
        ("inertia_ms", ["0", "300"], ["-1", "301"]),
        ("scroll_factor", ["0.1", "10.0"], ["0.09", "10.1"]),
    ] {
        for section in sections {
            let has = section == "input.gestures" || key != "scroll_factor";
            for (value, valid) in valid
                .map(|v| (v, has))
                .into_iter()
                .chain(invalid.map(|v| (v, false)))
            {
                let text = format!("[{section}]\n{key} = {value}");
                assert_eq!(both(&validator, &text), (valid, valid), "{text}");
            }
        }
    }
}

#[test]
fn commands_match_the_editor_schema() {
    let validator = config_validator();
    for (command, valid) in [
        ("['a']", true),
        ("['a', '']", true),
        ("[]", false),
        ("['']", false),
        ("['', 'a']", false),
        ("[\"a\\u0000\"]", false),
        ("['a', \"b\\u0000c\"]", false),
    ] {
        for section in ["input.gestures", "input.touch.gestures"] {
            let text = format!(
                "[[{section}.bindings]]\nfingers = 3\ngesture = 'swipe-up'\nspawn = {command}"
            );
            assert_eq!(both(&validator, &text), (valid, valid), "{text}");
        }
        let text = format!("[bindings]\n'Super+a' = {{ spawn = {command} }}");
        assert_eq!(both(&validator, &text), (valid, valid), "{text}");
    }
}

/// The actions of shares and virtual outputs are keys' alone: a gesture that names one is told
/// where it is and what a gesture takes.
#[test]
fn a_gesture_with_an_action_of_shares_is_told_what_it_takes() {
    for action in [
        "share-focused-window",
        "share-focused-output",
        "share-nothing",
        "send-to-virtual-output",
        "pointer-to-virtual-output",
    ] {
        let key = format!("[bindings]\n'Super+A' = '{action}'");
        assert!(parse(&key).is_ok(), "{key}");
        for section in ["input.gestures", "input.touch.gestures"] {
            let text = format!(
                "[[{section}.bindings]]\ngesture = 'swipe-up'\nfingers = 3\naction = '{action}'"
            );
            let Err(ConfigError::Invalid(problems)) = parse(&text) else {
                panic!("{text}: it was taken");
            };
            let [problem] = &problems[..] else {
                panic!("{text}: {problems:?}");
            };
            assert_eq!(problem.path, format!("{section}.bindings[0].action"));
            let told = format!("\"{action}\" is not one of \"previous-group\", ");
            assert!(problem.message.starts_with(&told), "{problem}");
        }
    }
}

/// A document that cannot be read is looked through with the schema: what a kind of device does
/// not take is told in words.
#[test]
fn what_does_not_go_with_another_key_is_told_beside_other_mistakes() {
    let text = "[[input.device]]\nkind = 'mouse'\ntouchpad = { tap = true }\n\
                calibration = [1, 0, 0, 0, 1, 0]\n[power]\ndpms_timeout = 'never'";
    let Err(ConfigError::Invalid(problems)) = parse(text) else {
        panic!("it was taken");
    };
    let told: Vec<_> = problems.iter().map(Problem::to_string).collect();
    assert_eq!(
        told[..2],
        [
            "input.device[0].calibration: cannot be set beside the other keys here",
            "input.device[0].touchpad: cannot be set beside the other keys here",
        ],
        "{told:?}"
    );
}

/// So is a command, once and as a whole.
#[test]
fn a_command_that_cannot_be_is_told_once_beside_other_mistakes() {
    for (command, words) in [
        ("['']", "the program is an empty string"),
        (
            "['a', \"b\\u0000c\"]",
            "an argument: a NUL character cannot be used",
        ),
    ] {
        let gesture = "fingers = 3\ngesture = 'swipe-up'";
        for (path, text) in [
            (
                "input.gestures.bindings[0].spawn",
                format!("[[input.gestures.bindings]]\n{gesture}\nspawn = {command}"),
            ),
            (
                "input.touch.gestures.bindings[0].spawn",
                format!("[[input.touch.gestures.bindings]]\n{gesture}\nspawn = {command}"),
            ),
            (
                "bindings.\"Super+a\".spawn",
                format!("[bindings]\n'Super+a' = {{ spawn = {command} }}"),
            ),
        ] {
            let text = format!("{text}\n[power]\ndpms_timeout = 'never'");
            let Err(ConfigError::Invalid(problems)) = parse(&text) else {
                panic!("it was taken: {text}");
            };
            let told: Vec<_> = problems.iter().map(Problem::to_string).collect();
            let of_command = told.iter().filter(|told| told.contains("spawn"));
            assert_eq!(
                of_command.collect::<Vec<_>>(),
                [&format!("{path}: {words}")],
                "{told:?}"
            );
        }
    }
}

#[test]
fn a_skydomes_path_matches_the_editor_schema() {
    let schema =
        serde_json::from_str(include_str!("../../../../data/schemas/config.schema.json")).unwrap();
    let validator = jsonschema::validator_for(&schema).unwrap();
    for (path, valid) in [
        ("", true),
        ("/srv/sky.png", true),
        ("~/sky.png", true),
        ("Pictures/sky.png", false),
        ("sky.png", false),
        ("./sky.png", false),
        ("~sky.png", false),
        ("~", false),
        ("a\n/sky.png", false),
    ] {
        let config = serde_json::json!({ "effects": { "cube": { "skydome_texture": path } } });
        assert_eq!(validator.is_valid(&config), valid, "{path:?}");
        assert_eq!(
            parse(&toml::to_string(&config).unwrap()).is_ok(),
            valid,
            "{path:?}"
        );
    }
}

#[test]
fn editor_suggests_only_toml_values_and_local_references() {
    for schema in [
        include_str!("../../../../data/schemas/config.schema.json"),
        include_str!("../../../../data/schemas/outputs.schema.json"),
    ] {
        assert!(!schema.contains("\"null\"") && !schema.contains(": null"));
        assert!(
            schema
                .lines()
                .filter(|line| line.contains("\"$ref\""))
                .all(|line| line.contains("\"#/definitions/"))
        );
    }
}

#[test]
fn a_table_cannot_be_given_as_an_ordered_list_or_a_word_as_a_table() {
    let bad = [
        "scanout = [false, false, true, true]",
        "input = { pointer = [] }",
        "startup = [[['foot'], 'never']]",
        "[policy]\nsource = { none = {} }",
        "[bindings]\nmod = 0",
        "[vrr]\nrule = [['a','b','on']]",
        "[capture]\nhide = [['a','b']]",
        "[effects]\nzoom = []",
    ];
    let accepted: Vec<_> = bad.into_iter().filter(|text| parse(text).is_ok()).collect();
    assert!(accepted.is_empty(), "{accepted:?}");
}

#[test]
fn mixed_errors_keep_integral_float_and_semantic_problems() {
    let Err(ConfigError::Invalid(issues)) =
        parse("[power]\ndpms_timeout = 3.0\n[cursor]\ntheme = '/a'\n[scanout]\nfoo = false")
    else {
        panic!()
    };
    assert_eq!(
        issues.into_iter().map(|p| p.path).collect::<Vec<_>>(),
        ["cursor.theme", "power.dpms_timeout", "scanout.foo"]
    );
}

// Omission is the only spelling of None in TOML. Present string alternatives as
// one enum so the same choices appear in completion and diagnostics.
fn toml_schema(schema: &mut schemars::Schema) {
    use serde_json::Value;
    if let Some(Value::Array(types)) = schema.get_mut("type") {
        types.retain(|kind| kind != "null");
        if types.len() == 1 {
            let ty = types.remove(0);
            schema.insert("type".into(), ty);
        }
    }
    if let Some(Value::Array(options)) = schema.get_mut("anyOf") {
        options.retain(|choice| choice["type"] != "null");
        if options.len() == 1 {
            let single = options.remove(0);
            schema.remove("anyOf");
            schema.insert("allOf".into(), Value::Array(vec![single]));
        }
    }
    if let Some(Value::Array(options)) = schema.get("oneOf")
        && options.iter().all(|opt| opt["const"].is_string())
    {
        let words = options.iter().map(|opt| opt["const"].clone()).collect();
        schema.remove("oneOf");
        schema.insert("type".into(), "string".into());
        schema.insert("enum".into(), Value::Array(words));
    }
    match schema.get_mut("default") {
        Some(Value::Null) => {
            schema.remove("default");
        }
        Some(Value::Object(defaults)) => defaults.retain(|_, value| !value.is_null()),
        _ => {}
    }
}

fn check_schema<T: schemars::JsonSchema>(file: &str) {
    let schema = schemars::generate::SchemaSettings::draft07()
        .with_transform(schemars::transform::RecursiveTransform(toml_schema))
        .into_generator()
        .into_root_schema_for::<T>();
    jsonschema::validator_for(schema.as_value()).expect("valid schema");
    let generated = serde_json::to_string_pretty(&schema).unwrap() + "\n";
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../data/schemas")
        .join(file);
    if std::env::var("KOKE_UPDATE_SCHEMAS").as_deref() == Ok("1") {
        std::fs::write(&path, &generated).unwrap();
    }
    assert!(
        std::fs::read_to_string(&path).unwrap() == generated,
        "update {file} with KOKE_UPDATE_SCHEMAS=1 cargo test -p kokewm-core --lib config::schema_tests::bundled_schemas"
    );
}

#[test]
fn bundled_schemas() {
    check_schema::<wire::Settings>("config.schema.json");
    check_schema::<crate::app::OutputDocument>("outputs.schema.json");
}

#[test]
fn typed_acceptance_never_uses_schema_diagnostics() {
    let before = diagnostics::uses();
    assert!(parse("[scanout]\nrelay = true").is_err());
    assert!(diagnostics::uses() > before);
    let after = diagnostics::uses();
    assert!(parse("[scanout]\noverlay = true").unwrap().scanout.overlay);
    assert!(parse("[power]\ndpms_timeout = 86401").is_err());
    assert!(parse("[scanout").is_err());
    assert_eq!(diagnostics::uses(), after);
}

#[test]
fn schema_diagnostics_preserve_nested_paths_and_literal_keys() {
    let Err(ConfigError::Invalid(issues)) = parse(
        r#"["x.y"]
a = 1
[scanout]
"foo/bar~" = true
direct = "yes"
[cursor]
size = 7
"#,
    ) else {
        panic!("invalid configuration")
    };
    assert_eq!(
        issues
            .iter()
            .map(|issue| issue.path.as_str())
            .collect::<Vec<_>>(),
        [
            r#""x.y""#,
            "cursor.size",
            r#"scanout."foo/bar~""#,
            "scanout.direct"
        ]
    );
}
