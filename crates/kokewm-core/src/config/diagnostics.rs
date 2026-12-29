// SPDX-License-Identifier: GPL-3.0-or-later
//! Extra diagnostics for rejected documents. Nothing decoded here is ever applied.
use std::sync::LazyLock;

use jsonschema::error::{TypeKind, ValidationErrorKind as Kind};
use serde_json::Value;

use super::{ConfigError, Problem, bindings, syntax_error, wire};

#[cfg(test)]
thread_local! {
    static USES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(super) fn uses() -> usize {
    USES.get()
}

struct Diagnostics {
    schema: Value,
    validator: jsonschema::Validator,
}

static CONFIG: LazyLock<Diagnostics> =
    LazyLock::new(|| Diagnostics::new(include_str!("../../../../data/schemas/config.schema.json")));
static OUTPUTS: LazyLock<Diagnostics> = LazyLock::new(|| {
    Diagnostics::new(include_str!("../../../../data/schemas/outputs.schema.json"))
});

pub(crate) fn diagnose_outputs(text: &str) -> Vec<String> {
    let Ok(table) = text.parse::<toml::Table>() else {
        return Vec::new();
    };
    let mut problems = OUTPUTS.problems(&table);
    problems.sort_by(|a, b| a.path.cmp(&b.path));
    problems.dedup_by(|a, b| a.path == b.path);
    problems.iter().map(Problem::to_string).collect()
}

pub(super) fn diagnose_config(
    text: &str,
    original: toml::de::Error,
) -> Result<Vec<Problem>, ConfigError> {
    let mut table: toml::Table = text.parse().map_err(|e| syntax_error(text, &e))?;
    let mut problems = CONFIG.problems(&table);
    if let Some(toml::Value::Table(bindings)) = table.remove("bindings") {
        bindings::diagnose(&bindings, &mut problems);
    }
    // Recover independent sections, including constraints JSON Schema cannot express
    // (e.g. an integral TOML float does not deserialize into a Rust integer).
    for (key, value) in table {
        if CONFIG.schema["properties"].get(&key).is_none() {
            continue;
        }
        recover_section(key, value, &mut problems);
    }
    if problems.is_empty() {
        problems.push(Problem {
            path: "config.toml".into(),
            message: original.to_string(),
        });
    }
    Ok(problems)
}

fn within(path: &str, parent: &str) -> bool {
    path.strip_prefix(parent)
        .is_some_and(|suffix| suffix.is_empty() || suffix.starts_with(['.', '[']))
}

// A rejected key can hide its siblings from Serde. Only retry on a smaller
// table, never shift indices in an array or report checks on a partial parent.
// Bound the work even if a large table contains thousands of unknown names.
fn recover_section(key: String, value: toml::Value, problems: &mut Vec<Problem>) {
    use serde_path_to_error::Segment;
    let mut section = toml::Value::Table(toml::Table::from_iter([(key.clone(), value)]));
    let mut removed = Vec::<String>::new();
    for _ in 0..8 {
        let error = match serde_path_to_error::deserialize::<_, wire::Settings>(section.clone()) {
            Ok(settings) => {
                let mut found = Vec::new();
                settings.into_config(&mut found);
                problems.extend(
                    found
                        .into_iter()
                        .filter(|p| !removed.iter().any(|path| within(path, &p.path))),
                );
                return;
            }
            Err(error) => error,
        };
        let mut path = String::new();
        let mut fields = Vec::new();
        let mut named = true;
        for segment in error.path() {
            match segment {
                Segment::Map { key } => {
                    path = child(&path, key);
                    fields.push(key.as_str());
                }
                Segment::Seq { index } => {
                    path.push_str(&format!("[{index}]"));
                    named = false;
                }
                Segment::Enum { .. } | Segment::Unknown => named = false,
            }
        }
        if path.is_empty() {
            path = key.clone();
        }
        if !problems.iter().any(|p| within(&p.path, &path)) {
            problems.push(Problem {
                path: path.clone(),
                message: error.inner().message().into(),
            });
        }
        if !named || fields.len() < 2 {
            return;
        }
        let Some((field, ancestors)) = fields.split_last() else {
            return;
        };
        let parent = ancestors
            .iter()
            .try_fold(&mut section, |node, name| node.get_mut(*name));
        if parent
            .and_then(toml::Value::as_table_mut)
            .and_then(|table| table.remove(*field))
            .is_none()
        {
            return;
        }
        removed.push(path);
    }
}

fn child(path: &str, key: &str) -> String {
    let key = if !key.is_empty()
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        key.to_owned()
    } else {
        format!("{key:?}")
    };
    if path.is_empty() {
        key
    } else {
        format!("{path}.{key}")
    }
}

fn key_path<'a>(root: &'a toml::Table, pointer: &str) -> (String, Option<&'a toml::Value>) {
    let mut path = String::new();
    let mut current = None;
    for part in pointer.split('/').skip(1) {
        let key = part.replace("~1", "/").replace("~0", "~");
        if let Some(items) = current.and_then(toml::Value::as_array) {
            path.push_str(&format!("[{key}]"));
            current = key.parse::<usize>().ok().and_then(|index| items.get(index));
        } else {
            path = child(&path, &key);
            current = current
                .and_then(toml::Value::as_table)
                .unwrap_or(root)
                .get(&key);
        }
    }
    (path, current)
}

/// What is wrong with the command whose argument is at `pointer`, if one is: it is told as a unit,
/// in the words of its own check.
fn command_problem(root: &toml::Table, pointer: &str) -> Option<Problem> {
    let (command, _) = pointer.rsplit_once('/')?;
    if !command.ends_with("/spawn") {
        return None;
    }
    let (path, argv) = key_path(root, command);
    let argv: Vec<String> = argv?.clone().try_into().ok()?;
    let error = bindings::valid_command(&argv, &()).err()?;
    Some(Problem {
        path,
        message: error.to_string(),
    })
}

fn article(kind: &str) -> String {
    if kind.starts_with(['a', 'e', 'i', 'o', 'u']) {
        format!("an {kind}")
    } else {
        format!("a {kind}")
    }
}

impl Diagnostics {
    fn new(text: &str) -> Self {
        let schema = serde_json::from_str(text).expect("bundled JSON Schema");
        let validator = jsonschema::validator_for(&schema).expect("valid bundled schema");
        Self { schema, validator }
    }

    fn problems(&self, table: &toml::Table) -> Vec<Problem> {
        #[cfg(test)]
        USES.set(USES.get() + 1);
        let Ok(instance) = serde_json::to_value(table) else {
            return Vec::new();
        };
        let mut problems = Vec::new();
        for error in self.validator.iter_errors(&instance) {
            self.report(table, &error, &mut problems);
        }
        problems
    }

    fn report(
        &self,
        root: &toml::Table,
        error: &jsonschema::ValidationError<'_>,
        problems: &mut Vec<Problem>,
    ) {
        let pointer = error.instance_path().as_str();
        if matches!(error.kind(), Kind::Pattern { .. } | Kind::MinLength { .. })
            && let Some(problem) = command_problem(root, pointer)
        {
            problems.push(problem);
            return;
        }
        let (path, input) = key_path(root, pointer);
        let value = error.instance().as_ref();
        let message = match error.kind() {
            Kind::AdditionalProperties { .. } if input.is_some_and(toml::Value::is_datetime) => {
                "expected a table, found a datetime".into()
            }
            Kind::AdditionalProperties { unexpected } => {
                problems.extend(unexpected.iter().map(|key| Problem {
                    path: child(&path, key),
                    message: "unknown key".into(),
                }));
                return;
            }
            Kind::Required { property } => {
                problems.push(Problem {
                    path: child(&path, property.as_str().unwrap_or_default()),
                    message: "missing".into(),
                });
                return;
            }
            Kind::AnyOf { context } | Kind::OneOfNotValid { context } => {
                let before = problems.len();
                for issue in context.iter().flatten() {
                    if issue.instance_path().as_str() != pointer
                        || matches!(
                            issue.kind(),
                            Kind::AdditionalProperties { .. } | Kind::Required { .. }
                        )
                    {
                        self.report(root, issue, problems);
                    }
                }
                if problems.len() != before {
                    return;
                }
                "does not match an allowed value".into()
            }
            Kind::Type {
                kind: TypeKind::Single(kind),
            } => {
                let expected = kind.to_string();
                let expected = if expected == "object" {
                    "table"
                } else {
                    expected.as_str()
                };
                let found = input.map_or("table", toml::Value::type_str);
                if expected == "number"
                    && input
                        .and_then(toml::Value::as_float)
                        .is_some_and(|v| !v.is_finite())
                {
                    "expected a finite number".into()
                } else {
                    format!("expected {}, found {}", article(expected), article(found))
                }
            }
            Kind::Enum { options } if value.is_string() => {
                let names = options
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(Value::to_string)
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("{value} is not one of {names}")
            }
            Kind::Enum { .. } => return,
            // What another key of the table leaves no room for.
            Kind::FalseSchema | Kind::MaxProperties { limit: 0 } => {
                "cannot be set beside the other keys here".into()
            }
            Kind::Maximum { .. } | Kind::Minimum { .. } => {
                let parent = error
                    .schema_path()
                    .as_str()
                    .rsplit_once('/')
                    .and_then(|(path, _)| self.schema.pointer(path));
                match parent {
                    Some(range) if range["minimum"].is_number() && range["maximum"].is_number() => {
                        format!(
                            "{value} is out of range ({} to {})",
                            range["minimum"], range["maximum"]
                        )
                    }
                    _ => error.to_string(),
                }
            }
            // How the schema has it that a table needs one key of some.
            Kind::Not { schema } if schema["properties"].is_object() => {
                let keys = schema["properties"].as_object().into_iter().flatten();
                let keys: Vec<&str> = keys.map(|(key, _)| key.as_str()).collect();
                format!("needs one of {}", keys.join(", "))
            }
            _ => error.to_string(),
        };
        problems.push(Problem { path, message });
    }
}
