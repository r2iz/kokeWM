<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# 外部ツールからの出力構成の変更

wlr-output-management の `test` と `apply` はそれぞれ複数の出力をまとめて処理する。結果は成功、拒否、適用に失敗して元の構成に戻せた場合、復旧にも失敗した場合の 4 通りに分ける。設計の根拠は [ADR-030](../adr/0030-shell-protocols.md) の決定 16、17、20 を参照。

## 1. 要求と結果の型

[実装の型定義](../../crates/kokewm-core/src/app/output_change.rs)では、クライアントが指定した全出力の設定を `HeadsChange` にまとめ、`HeadsChangeOutcome` で結果を返す。serial の検証は構成変更の前に済ませる。

以下の 2 例は設計時の擬似コード。エラーの分類とフィールドは実装と異なる。実際の応答は 3 章の表を参照。

```rust
/// A change of every head at once, as an output-management client asks for it (m6-plan
/// 3.18): what each connected monitor is to be. Never a color: the color the app wants of a
/// monitor (HDR, its SDR white, its luminances) stays as it is (m5b-plan 3.30).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct HeadsChange {
    /// Each connected head's monitor once, enabled with its settings or disabled.
    pub(crate) heads: Vec<(HeadIdentity, HeadWanted)>,
}

/// What a change wants of one head.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum HeadWanted {
    Disabled,
    Enabled(HeadSettings),
}

/// The settings an output-management client sets of a head: those it does not set stay.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub(crate) struct HeadSettings {
    pub(crate) mode: Option<ModeSpec>,
    pub(crate) position: Option<Point<i32, GlobalLogical>>,
    pub(crate) scale: Option<Scale120>,
    pub(crate) transform: Option<Transform>,
    /// `adaptive_sync`: on keeps the monitor's VRR mode (on demand if it is off), off is off.
    pub(crate) adaptive_sync: Option<bool>,
}

/// What became of a [`HeadsChange`].
#[derive(Debug)]
pub(crate) enum HeadsChangeOutcome {
    /// Everything was applied, and the change is now what the app wants.
    Applied,
    /// Nothing was touched: the change was refused before (the rules, the TEST, a stale
    /// preparation, a paused session).
    Refused(HeadsChangeRefusal),
    /// Something failed while applying, and every head was put back as it was.
    RolledBack(HeadsChangeFailure),
    /// Putting the heads back failed too: `off` are off (the heads show what they show).
    RollbackFailed {
        cause: HeadsChangeFailure,
        off: Vec<HeadId>,
    },
}
```

```rust
pub(crate) enum HeadsChangeRefusal {
    /// The backend does not change its outputs while running (nested, headless).
    Unsupported,
    /// The session is paused (another VT is shown).
    Paused,
    /// The rebuild after a device loss failed: kokeWM is stopping (exit code 1).
    NoDevice,
    /// The change names a monitor that is not connected, or leaves one out.
    Heads,
    /// The change turns every head off (m6-plan 3.22).
    AllOff,
    /// A head has no such mode, or a custom mode (M6 sets none: 12.9 (ii)).
    Mode { head: HeadId },
    /// The heads to drive need more CRTCs than the device shares (`ConfigureError::NoCrtc`).
    NoCrtc { head: HeadId },
    /// A scale out of `Scale120`'s range, or VRR asked of a head without it.
    Setting { head: HeadId },
    /// The rules refuse it (`config.toml`'s `[outputs]`: HDR above its refresh).
    Rules(PlanError),
    /// KMS refused the TEST of the whole device.
    Test(String),
    /// The device kept changing: still stale after two preparations (3.21 (c)).
    Stale,
}

pub(crate) enum HeadsChangeFailure {
    /// KMS refused a head on the way (`ApplyError::Failed`, `ConfigureError::Refused`).
    Head { head: HeadId, reason: String },
    /// The backend refused a head's power or color step (`Configured::refused`).
    Step { head: HeadId, step: Step },
    /// A head's HDR mode plan lost its color after the modeset (`Configured::unfinished`).
    HdrPlan { head: HeadId },
}
```

## 2. TTY で構成を変更する手順

1. 使用済みの configuration、古い serial、設定していない出力の順に確認する。次にセッションが有効で GPU を使えるか確認する。
2. 接続中の全出力が一度ずつ指定されていることを確認する。全出力の無効化、未対応のモードや VRR、カスタムモード、範囲外のスケールは拒否する。HDR の制限でリフレッシュレートが変わる要求も拒否する。
3. `HeadWanted::output_settings` で各出力の設定を変換し、`OutputWishes::changed_many` で候補をまとめる。以前 KMS に拒否された出力も、今回明示的に有効化されたら再試行する。
4. `test` では候補に対して KMS の TEST だけを実行する。`apply` では同じ検証をやり直し、構成変更の間は候補を `desired` として使う。候補の VRR 設定を TEST とモード設定に渡す。モード、色、電源の変更がすべて正常に完了したら、VRR の指定を含む希望構成を確定する。
5. 適用途中で失敗したら、実際の表示状態を起点にモード、色、電源、VRR を元に戻す。一括復旧の TEST が拒否されたら出力ごとに復旧を試みる。現在のルールで復元できない HDR 出力は SDR に戻し、色設定の復旧に失敗したとみなす。
6. 最後に実際の表示に合わせてレイアウトを更新する。要求への応答を返してから、公開状態に変更があれば差分と `done(serial)` を送る。

`outputs.toml` には保存しない。一部しか適用できなかった候補は破棄するので、再接続や設定の再読み込みで同じ候補が復活することはない。

## 3. プロトコルの応答

| 条件または結果 | 応答 | 構成の扱い |
|---|---|---|
| 使用済みの configuration | `already_used` | プロトコルエラー |
| serial が古い | `cancelled` イベント | 変更なし |
| 未設定の出力がある | `unconfigured_head` | プロトコルエラー |
| `test` が成功 | `succeeded` | 変更なし。リソースも予約しない |
| `Applied` | `succeeded` | 候補を確定 |
| `Refused` | `failed` | 適用前に拒否 |
| `RolledBack` | `failed` | 元の構成に復旧 |
| `RollbackFailed { cause, off }` | `failed` | 実際の状態を通知し、復旧できなかった電源や色の指定を取り消す |

## 4. 検証

[TTY の実装](../../crates/kokewm-core/src/app/tty/heads_change.rs)では構成変更を同期的に処理する。その間は入力処理が止まるため、[S11](m6-s11.md) では TEST と復旧を含む所要時間 `held_us` を 250 ms と比較する。失敗時には表示状態と希望構成の両方を確認する。
