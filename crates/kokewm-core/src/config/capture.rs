// SPDX-License-Identifier: GPL-3.0-or-later
//! `[capture]`: what the outputs show while anything captures (m6-plan 4.6 and 3 の 41), what
//! a capture gets while a cursor of the policy's shows (judgment-log 140), what a share of a
//! window shows around it (judgment-log 144), and what the captures are not to show
//! (`[[capture.hide]]`; ADR-045).

use std::sync::Arc;

use garde::Validate;
use serde::Deserialize;

use super::pattern::{NamePattern, no_nul};
use super::{Problem, validate_section};
use crate::capture::{HideFrom, Names, Subject};

/// `[capture]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CaptureConfig {
    /// Offer PQ monitor streams to compatible PipeWire consumers.
    pub(crate) pipewire_hdr: bool,
    /// `indicator`: `"badge"` (the default) or `"none"`.
    pub(crate) indicator: IndicatorStyle,
    /// `policy_cursor`: `"theme"` (the default), `"embed"` or `"image"`.
    pub(crate) policy_cursor: PolicyCursorCapture,
    /// `window_decoration`: `"frame"` (the default) or `"none"`: what a share of a window
    /// shows around it.
    pub(crate) window_decoration: WindowDecorationCapture,
    /// `switchable_share`: whether the portal's dialog lists a share whose contents the user
    /// switches while it runs (on by default; ADR-051).
    pub(crate) switchable_share: bool,
    /// `virtual_monitor`: whether a share can have a monitor made for it (off by default;
    /// ADR-051).
    pub(crate) virtual_monitor: bool,
    /// `[[capture.hide]]`: any rule that matches hides.
    pub(crate) hide: Vec<HideRule>,
}

impl Default for CaptureConfig {
    fn default() -> Self {
        Settings::default().config()
    }
}

/// One `[[capture.hide]]`: what it hides, and from which captures.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HideRule {
    pub(crate) what: Hidden,
    pub(crate) from: HideFrom,
}

/// What a `[[capture.hide]]` is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Hidden {
    /// The windows each pattern given matches (one is).
    Window {
        app_id: Option<NamePattern>,
        title: Option<NamePattern>,
    },
    /// The layer-shell surfaces of a namespace.
    Layer { namespace: NamePattern },
}

impl CaptureConfig {
    /// What the windows of `app_id` and `title` are hidden from, if a rule matches them.
    pub(crate) fn hides_window(&self, app_id: &str, title: &str) -> Option<HideFrom> {
        self.widest(|what| match what {
            Hidden::Window {
                app_id: app_ids,
                title: titles,
            } => {
                app_ids.as_ref().is_none_or(|p| p.matches(app_id))
                    && titles.as_ref().is_none_or(|p| p.matches(title))
            }
            Hidden::Layer { .. } => false,
        })
    }

    /// What the layer-shell surfaces of `namespace` are hidden from, if a rule matches them.
    pub(crate) fn hides_layer(&self, namespace: &str) -> Option<HideFrom> {
        self.widest(|what| match what {
            Hidden::Window { .. } => false,
            Hidden::Layer { namespace: pattern } => pattern.matches(namespace),
        })
    }

    /// What a window's contents are hidden from, if a rule matches any of the `names` that count
    /// for them.
    pub(crate) fn hides_contents<'a>(
        &self,
        names: impl IntoIterator<Item = &'a Arc<Names>>,
    ) -> Option<HideFrom> {
        if self.hide.is_empty() {
            return None;
        }
        (names.into_iter())
            .filter_map(|names| match names.are_lost() {
                true => self.widest(|what| matches!(what, Hidden::Window { .. })),
                false => self.hides_window(&names.app_id, &names.title),
            })
            .max()
    }

    /// What `subject` is hidden from, if a rule matches it.
    pub(crate) fn hides(&self, subject: &Subject) -> Option<HideFrom> {
        match subject {
            Subject::Window(names) => self.hides_contents(names.iter()),
            Subject::Panel(namespace) => self.hides_layer(namespace),
        }
    }

    /// The widest of what the rules for what `matches` hide from.
    fn widest(&self, matches: impl Fn(&Hidden) -> bool) -> Option<HideFrom> {
        let rules = self.hide.iter().filter(|rule| matches(&rule.what));
        rules.map(|rule| rule.from).max()
    }
}

/// What a share of a window (an ext-image-copy toplevel capture, a window's screen cast)
/// shows around the window (`[capture] window_decoration`; judgment-log 144).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(field_identifier, rename_all = "kebab-case")]
pub(crate) enum WindowDecorationCapture {
    /// The window's frame: its geometry and the title bar and border kokeWM decorates it with
    /// (no shadow), at the frame's size.
    #[default]
    Frame,
    /// The window's geometry alone.
    None,
}

/// What a capture whose consumer draws the cursor itself (a screen cast's cursor
/// metadata) gets while a cursor of the policy's shows (`[capture] policy_cursor`).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(field_identifier, rename_all = "kebab-case")]
pub(crate) enum PolicyCursorCapture {
    /// The plain cursor (the theme's shape or the client's cursor surface), never the
    /// policy's: the policy's cursor is drawn on the outputs alone.
    #[default]
    Theme,
    /// An output's screen cast draws the policy's cursor into its frames, as a cast that
    /// embeds the cursor does, and tells its consumer a cursor that draws nothing; a
    /// window's cast and a cursor session keep the plain cursor.
    Embed,
    /// Every capture whose consumer draws the cursor itself (an output's or a window's
    /// screen cast, a cursor session) gets the policy's cursor's picture as the cursor's
    /// image (one that decorates the plain cursor with the plain cursor in front of it).
    Image,
}

/// How the outputs show that something captures (`[capture] indicator`).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(field_identifier, rename_all = "kebab-case")]
pub(crate) enum IndicatorStyle {
    /// A red badge at every output's top-right corner, on its scanout alone: no capture
    /// shows it (`app::capture::indicator`).
    #[default]
    Badge,
    /// Nothing.
    None,
}

/// What the outputs show while anything captures, and what the captures show.
#[derive(Deserialize, Validate)]
#[cfg_attr(
    test,
    derive(schemars::JsonSchema),
    schemars(rename = "CaptureSettings")
)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Settings {
    /// Offer PQ monitor streams to compatible PipeWire consumers.
    #[garde(skip)]
    pipewire_hdr: bool,
    /// What the outputs show while anything captures.
    #[garde(skip)]
    indicator: IndicatorStyle,
    /// What a capture whose consumer draws the cursor itself gets for a cursor of the policy's.
    #[garde(skip)]
    policy_cursor: PolicyCursorCapture,
    /// What a share of a window shows around it.
    #[garde(skip)]
    window_decoration: WindowDecorationCapture,
    /// List a share whose contents can be switched while it runs among the windows of the
    /// portal's dialog.
    #[garde(skip)]
    switchable_share: bool,
    /// Let a share have a monitor made for it: the virtual monitor of the portal's dialog.
    #[garde(skip)]
    virtual_monitor: bool,
    /// Windows and panels that captures show as black. Any matching rule hides.
    #[garde(dive)]
    #[serde(deserialize_with = "super::wire::tables")]
    hide: Vec<HideSettings>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            pipewire_hdr: false,
            indicator: IndicatorStyle::default(),
            policy_cursor: PolicyCursorCapture::default(),
            window_decoration: WindowDecorationCapture::default(),
            switchable_share: true,
            virtual_monitor: false,
            hide: Vec::new(),
        }
    }
}

#[derive(Deserialize, Validate)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
// A rule is for windows (app_id, title) or for panels (namespace).
#[cfg_attr(test, schemars(extend("oneOf" = [
    {"required": ["namespace"], "properties": {"app_id": false, "title": false}},
    {"anyOf": [{"required": ["app_id"]}, {"required": ["title"]}], "properties": {"namespace": false}},
])))]
#[serde(deny_unknown_fields)]
#[garde(custom(HideSettings::require_one_kind))]
struct HideSettings {
    /// Match a window's entire app ID. An asterisk matches any sequence of characters.
    #[garde(length(min = 1), inner(custom(no_nul)))]
    #[cfg_attr(test, schemars(extend("pattern" = r"^[^\u0000]+$")))]
    app_id: Option<String>,
    /// Match a window's entire title. An asterisk matches any sequence of characters.
    #[garde(length(min = 1), inner(custom(no_nul)))]
    #[cfg_attr(test, schemars(extend("pattern" = r"^[^\u0000]+$")))]
    title: Option<String>,
    /// Match a layer-shell surface's entire namespace. An asterisk matches any sequence of
    /// characters.
    #[garde(length(min = 1), inner(custom(no_nul)))]
    #[cfg_attr(test, schemars(extend("pattern" = r"^[^\u0000]+$")))]
    namespace: Option<String>,
    /// Which captures show it as black.
    #[serde(default)]
    #[garde(skip)]
    from: HideFrom,
}

impl HideSettings {
    fn require_one_kind(&self, _: &()) -> garde::Result {
        let window = self.app_id.is_some() || self.title.is_some();
        let message = match (window, self.namespace.is_some()) {
            (false, false) => "a rule needs app_id, title or namespace (it would hide everything)",
            (true, true) => {
                "a rule is for windows (app_id, title) or for panels (namespace), not for both"
            }
            _ => return Ok(()),
        };
        Err(garde::Error::new(message))
    }

    /// The rule, once it was validated.
    fn into_rule(self) -> HideRule {
        let what = match self.namespace {
            Some(namespace) => Hidden::Layer {
                namespace: NamePattern::new(namespace),
            },
            None => Hidden::Window {
                app_id: self.app_id.map(NamePattern::new),
                title: self.title.map(NamePattern::new),
            },
        };
        HideRule {
            what,
            from: self.from,
        }
    }
}

impl Settings {
    pub(super) fn into_config(self, problems: &mut Vec<Problem>) -> CaptureConfig {
        if !validate_section("capture", &self, problems) {
            return CaptureConfig::default();
        }
        self.config()
    }

    /// The configuration these settings say.
    fn config(self) -> CaptureConfig {
        CaptureConfig {
            pipewire_hdr: self.pipewire_hdr,
            indicator: self.indicator,
            policy_cursor: self.policy_cursor,
            window_decoration: self.window_decoration,
            switchable_share: self.switchable_share,
            virtual_monitor: self.virtual_monitor,
            hide: (self.hide.into_iter())
                .map(HideSettings::into_rule)
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Config, ConfigError, parse};

    fn capture(source: &str) -> CaptureConfig {
        let Config { capture, .. } = parse(source).expect("a configuration");
        capture
    }

    #[test]
    fn nothing_is_hidden_without_a_rule() {
        let config = capture("");
        assert_eq!(config.hides_window("app", "title"), None);
        assert_eq!(config.hides_layer("notifications"), None);
    }

    #[test]
    fn a_rule_hides_what_all_its_patterns_match_from_what_it_says() {
        let config = capture(
            r#"
            [[capture.hide]]
            app_id = "org.example.*"
            title = "*secret*"
            [[capture.hide]]
            app_id = "vault"
            from = "captures"
            [[capture.hide]]
            namespace = "notifications"
            "#,
        );
        let (shares, captures) = (Some(HideFrom::Shares), Some(HideFrom::Captures));
        assert_eq!(config.hides_window("org.example.Mail", "a secret"), shares);
        assert_eq!(config.hides_window("org.example.Mail", "news"), None);
        assert_eq!(config.hides_window("other", "a secret"), None);
        assert_eq!(config.hides_window("vault", ""), captures);
        assert_eq!(config.hides_layer("notifications"), shares);
        assert_eq!(config.hides_layer("panel"), None);
        assert_eq!(
            config.hides_window("notifications", "notifications"),
            None,
            "a namespace is no window's name"
        );
    }

    #[test]
    fn a_subject_is_hidden_as_the_widest_of_its_names() {
        let config = capture(
            r#"
            [[capture.hide]]
            title = "*Bank*"
            from = "captures"
            [[capture.hide]]
            app_id = "browser"
            [[capture.hide]]
            namespace = "notifications"
            "#,
        );
        let called = |title: &str| Arc::new(Names::new("browser", title));
        let window = |titles: &[&str]| {
            let names: Vec<_> = titles.iter().map(|t| called(t)).collect();
            Subject::Window(names.into())
        };
        let (shares, captures) = (Some(HideFrom::Shares), Some(HideFrom::Captures));
        assert_eq!(config.hides(&window(&["News"])), shares);
        assert_eq!(config.hides(&window(&["News", "My Bank"])), captures);
        assert_eq!(config.hides(&window(&[])), None);
        let lost = [called("News"), Arc::new(Names::lost())];
        assert_eq!(config.hides_contents(&lost), captures, "it may be any");
        assert_eq!(CaptureConfig::default().hides_contents(&lost), None);
        let panel = |namespace: &str| Subject::Panel(namespace.to_owned());
        assert_eq!(config.hides(&panel("notifications")), shares);
        assert_eq!(config.hides(&panel("My Bank")), None);
    }

    #[test]
    fn the_widest_rule_that_matches_decides() {
        let config = capture(
            r#"
            [[capture.hide]]
            app_id = "vault"
            from = "captures"
            [[capture.hide]]
            title = "*"
            from = "shares"
            "#,
        );
        assert_eq!(config.hides_window("vault", ""), Some(HideFrom::Captures));
        assert_eq!(config.hides_window("other", ""), Some(HideFrom::Shares));
    }

    #[test]
    fn a_rule_of_no_or_of_both_kinds_is_a_problem_of_its_own_path() {
        let Err(ConfigError::Invalid(problems)) = parse(
            r#"
            [[capture.hide]]
            from = "captures"
            [[capture.hide]]
            app_id = "a"
            namespace = "b"
            [[capture.hide]]
            title = ""
            [[capture.hide]]
            namespace = "a\u0000b"
            "#,
        ) else {
            panic!("expected invalid rules");
        };
        let mut paths: Vec<_> = problems.iter().map(|p| p.path.as_str()).collect();
        paths.sort_unstable();
        assert_eq!(
            paths,
            [
                "capture.hide[0]",
                "capture.hide[1]",
                "capture.hide[2].title",
                "capture.hide[3].namespace",
            ]
        );
    }
}
