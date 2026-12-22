// SPDX-License-Identifier: GPL-3.0-or-later
//! What the rich controls say, in Japanese and English. Control never implies viewing nor
//! the other way around: a text about one says so about the other.

use super::typography::Phrase;
use crate::app::agent::{Access, Grant, Scope, SeatMode};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Language {
    Japanese,
    English,
}

impl Language {
    pub(super) fn of(locale: &str) -> Self {
        let language = locale.split(['_', '-', '.', '@']).next();
        if language.is_some_and(|l| l.eq_ignore_ascii_case("ja")) {
            Self::Japanese
        } else {
            Self::English
        }
    }

    fn say(self, ja: &str, en: &str) -> Phrase {
        let native = match self {
            Self::Japanese => ja,
            Self::English => en,
        };
        Phrase::fixed(native, en)
    }

    pub(super) fn title(self, request: &Grant) -> Phrase {
        match (request.controls(), request.scope) {
            (true, Scope::Window(_)) => {
                self.say("ウィンドウの操作を許可しますか？", "Allow window control?")
            }
            (true, Scope::Desktop) => self.say(
                "デスクトップの操作を許可しますか？",
                "Allow desktop control?",
            ),
            (false, Scope::Window(_)) => {
                self.say("ウィンドウの閲覧を許可しますか？", "Allow window viewing?")
            }
            (false, Scope::Desktop) => self.say(
                "デスクトップの閲覧を許可しますか？",
                "Allow desktop viewing?",
            ),
        }
    }

    pub(super) fn whole_desktop(self) -> Phrase {
        self.say("デスクトップ全体", "Entire desktop")
    }

    pub(super) fn all_displays(self) -> Phrase {
        self.say("すべてのディスプレイ", "All displays")
    }

    /// What approving `request` permits, then what it means for the user.
    pub(super) fn permits(self, request: &Grant, active: &[Grant]) -> Vec<Phrase> {
        let window = matches!(request.scope, Scope::Window(_));
        let mut lines = Vec::new();
        match request.access {
            Access::Input(seat) => {
                lines.push(if window {
                    self.say(
                        "このウィンドウでクリック、スクロール、キー入力ができます",
                        "It can click, scroll and type in this window.",
                    )
                } else {
                    self.say(
                        "すべてのアプリでクリック、スクロール、キー入力ができます",
                        "It can click, scroll and type in every app.",
                    )
                });
                lines.push(if window {
                    self.say(
                        "許可中は、あなたはこのウィンドウを操作できません",
                        "You cannot use this window meanwhile.",
                    )
                } else {
                    self.say(
                        "許可中は、あなたはアプリを操作できません",
                        "You cannot use your apps meanwhile.",
                    )
                });
                lines.push(match seat {
                    SeatMode::Separate => self.say(
                        "エージェント専用のポインターとキーボードを使います",
                        "It uses a pointer and keyboard of its own.",
                    ),
                    SeatMode::Existing => self.say(
                        "アプリには、あなた自身の入力と同じように届きます",
                        "To apps, its input looks like your own.",
                    ),
                });
            }
            Access::Screen => {
                lines.push(if window {
                    self.say(
                        "このウィンドウの表示内容を画像で取得できます",
                        "It can take images of this window.",
                    )
                } else {
                    self.say(
                        "すべてのディスプレイの表示内容を画像で取得できます",
                        "It can take images of all displays.",
                    )
                });
                lines.push(self.say(
                    "あなたの操作はそのまま続けられます",
                    "You can keep working as usual.",
                ));
            }
        }
        lines.push(self.other_access(request, active));
        lines
    }

    /// What the same connection may do besides `request`, of the other kind of access.
    fn other_access(self, request: &Grant, active: &[Grant]) -> Phrase {
        let others = || {
            (active.iter()).filter(|g| g.peer == request.peer && g.controls() != request.controls())
        };
        let whole = others().any(|g| g.scope == Scope::Desktop || g.scope == request.scope);
        let part = request.scope == Scope::Desktop && others().next().is_some();
        match (request.controls(), whole, part) {
            (true, true, _) => self.say(
                "閲覧は許可済みです。許可すると閲覧と操作の両方ができます",
                "It can already view this, and could then do both.",
            ),
            (true, false, true) => self.say(
                "一部のウィンドウの閲覧は許可済みです",
                "It can already view some of the windows.",
            ),
            (true, false, false) => self.say(
                "画面の閲覧は含みません",
                "Viewing the screen is not included.",
            ),
            (false, true, _) => self.say(
                "操作は許可済みです。許可すると閲覧と操作の両方ができます",
                "It can already control this, and could then do both.",
            ),
            (false, false, true) => self.say(
                "一部のウィンドウの操作は許可済みです",
                "It can already control some of the windows.",
            ),
            (false, false, false) => self.say("操作は含みません", "Control is not included."),
        }
    }

    pub(super) fn conflict(self) -> Phrase {
        self.say(
            "許可すると「終了予定」の許可は終了します",
            "Allowing this ends the grants marked \"Ends\".",
        )
    }

    pub(super) fn lasts(self) -> Phrase {
        self.say("許可すると 5 分間有効", "Lasts 5 minutes once allowed")
    }

    /// What stands before and after the seconds left to decide.
    pub(super) fn seconds_left(self) -> (Phrase, Phrase) {
        (self.say("残り", ""), self.say("秒", "s left"))
    }

    pub(super) fn deny(self) -> Phrase {
        self.say("拒否", "Deny")
    }

    pub(super) fn allow(self, request: &Grant, conflict: bool) -> Phrase {
        match (conflict, request.controls()) {
            (true, _) => self.say("切り替えて許可", "Switch and allow"),
            (false, true) => self.say("操作を許可", "Allow control"),
            (false, false) => self.say("閲覧を許可", "Allow viewing"),
        }
    }

    pub(super) fn doing(self, grant: &Grant) -> Phrase {
        if grant.controls() {
            self.say("操作中", "Control")
        } else {
            self.say("閲覧中", "View")
        }
    }

    pub(super) fn ends(self) -> Phrase {
        self.say("終了予定", "Ends")
    }

    pub(super) fn take(self, grant: &Grant) -> Phrase {
        if grant.controls() {
            self.say("取り戻す", "Take back")
        } else {
            self.say("閲覧を終了", "Stop viewing")
        }
    }

    pub(super) fn take_all(self) -> Phrase {
        self.say("すべて終了", "Stop all")
    }

    pub(super) fn summary(self, active: &[Grant]) -> Phrase {
        let controls = active.iter().filter(|g| g.controls()).count();
        let views = active.len() - controls;
        match (controls, views) {
            (n, 0) => self.say(
                &format!("エージェントが {n} 件を操作中"),
                &format!("{n} under agent control"),
            ),
            (0, n) => self.say(
                &format!("エージェントが {n} 件を閲覧中"),
                &format!("{n} viewed by agents"),
            ),
            (c, v) => self.say(
                &format!("操作中 {c} 件 · 閲覧中 {v} 件"),
                &format!("{c} controlled, {v} viewed"),
            ),
        }
    }

    pub(super) fn badge(self, peer: u64) -> Phrase {
        self.say(
            &format!("操作中 · Agent #{peer}"),
            &format!("Agent #{peer} in control"),
        )
    }

    /// The notices are the protocol's English reasons.
    pub(super) fn notice(self, reason: &str) -> Phrase {
        let ja = match reason {
            "Control returned" => "許可を取り消しました",
            "Agent returned control" => "エージェントが許可を返却しました",
            "Access expired" => "許可の期限が切れました",
            "Agent disconnected" => "エージェントが切断しました",
            "Window closed" => "ウィンドウが閉じられました",
            "Display unavailable" => "ディスプレイを使用できません",
            "Target unavailable" => "対象を使用できません",
            "Agent seat unavailable" => "エージェントの入力を準備できません",
            _ => return Phrase::outside(reason),
        };
        self.say(ja, reason)
    }
}
