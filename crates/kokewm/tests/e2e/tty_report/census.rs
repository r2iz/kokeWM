// SPDX-License-Identifier: GPL-3.0-or-later
//! kokeWM's census as `kokectl debug census` prints it, one kind a line with its count and
//! bytes, and what changed between two of them: s6-scale (m2-plan 7.5) takes one before
//! its scale churn and one after it, with the outputs back at their scales.

/// The census: each kind's name, count and bytes, in the printed order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Census {
    pub(crate) kinds: Vec<(String, u64, u64)>,
}

/// A kind whose count or bytes changed: its name, and its count and bytes before and after
/// (a kind missing on one side counts 0).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct KindChange {
    pub(crate) name: String,
    pub(crate) before: (u64, u64),
    pub(crate) after: (u64, u64),
}

/// The census kinds a scale churn must leave as they were (m2-plan 2.1 (6)): the clients and
/// their surfaces and windows, the heads and their outputs' globals. The others (textures,
/// images, caches) may hold what the churn's other scales made a while longer.
pub(crate) const KEPT_BY_A_SCALE_CHURN: [&str; 5] = [
    "clients",
    "surfaces",
    "toplevels",
    "tty.outputs",
    "app.output_globals",
];

/// Reads `kokectl debug census`'s text: an error names the first line that is not a kind.
pub(crate) fn parse(text: &str) -> Result<Census, String> {
    let kinds = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            let mut words = line.split_whitespace();
            match (words.next(), words.next(), words.next(), words.next()) {
                (Some(name), Some(count), Some(bytes), None) => {
                    match (count.parse(), bytes.parse()) {
                        (Ok(count), Ok(bytes)) => Ok((name.to_owned(), count, bytes)),
                        _ => Err(format!("not a census kind: {line}")),
                    }
                }
                _ => Err(format!("not a census kind: {line}")),
            }
        })
        .collect::<Result<_, _>>()?;
    Ok(Census { kinds })
}

/// The kinds whose count or bytes changed from `before` to `after`, in `before`'s order and
/// then the new kinds'.
pub(crate) fn changes(before: &Census, after: &Census) -> Vec<KindChange> {
    let of = |census: &Census, name: &str| {
        census
            .kinds
            .iter()
            .find(|(n, ..)| n == name)
            .map_or((0, 0), |&(_, count, bytes)| (count, bytes))
    };
    let names = before.kinds.iter().chain(
        after
            .kinds
            .iter()
            .filter(|(name, ..)| !before.kinds.iter().any(|(n, ..)| n == name)),
    );
    names
        .map(|(name, ..)| KindChange {
            name: name.clone(),
            before: of(before, name),
            after: of(after, name),
        })
        .filter(|change| change.before != change.after)
        .collect()
}

impl KindChange {
    /// `surfaces 12 -> 13 (bytes 0 -> 0)`.
    pub(crate) fn named(&self) -> String {
        format!(
            "{} {} -> {} (bytes {} -> {})",
            self.name, self.before.0, self.after.0, self.before.1, self.after.1
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Census, KindChange, changes, parse};

    const BEFORE: &str = "\
clients                       5             0
surfaces                     12             0
gpu.image.shm                 4      33177600
";

    #[test]
    fn the_printed_census_is_read() {
        assert_eq!(
            parse(BEFORE).unwrap(),
            Census {
                kinds: vec![
                    ("clients".to_owned(), 5, 0),
                    ("surfaces".to_owned(), 12, 0),
                    ("gpu.image.shm".to_owned(), 4, 33_177_600),
                ]
            }
        );
        assert_eq!(parse("").unwrap(), Census::default());
        let error = parse("clients 5\n").unwrap_err();
        assert!(error.contains("clients 5"), "{error}");
        assert!(parse("clients five 0\n").is_err());
    }

    #[test]
    fn the_kinds_that_changed_are_named_with_both_sides() {
        let after = parse("clients 5 0\nsurfaces 13 0\ngpu.image.shm 4 33177600\napp.popups 1 0\n")
            .unwrap();
        let changed = changes(&parse(BEFORE).unwrap(), &after);
        assert_eq!(
            changed,
            [
                KindChange {
                    name: "surfaces".to_owned(),
                    before: (12, 0),
                    after: (13, 0),
                },
                KindChange {
                    name: "app.popups".to_owned(),
                    before: (0, 0),
                    after: (1, 0),
                },
            ]
        );
        assert_eq!(changed[0].named(), "surfaces 12 -> 13 (bytes 0 -> 0)");
        assert!(changes(&after, &after).is_empty());
    }
}
