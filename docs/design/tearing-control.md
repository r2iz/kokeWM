<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Wayland の tearing-control-v1

すべてのクライアントに公開する。次の表が対応プロトコルと全リクエストの一覧である。登録は `app/globals/timing.rs`、処理は `protocols/tearing_control.rs` に置く。

| インターフェース | 版 | リクエスト | 動作 |
| --- | --- | --- | --- |
| wp_tearing_control_manager_v1 | 1 | get_tearing_control | 同じ wl_surface に二つ目を作ると manager の tearing_control_exists |
| wp_tearing_control_manager_v1 | 1 | destroy | 作成済みの control は有効 |
| wp_tearing_control_v1 | 1 | set_presentation_hint | vsync（既定）または async を次の commit に予約 |
| wp_tearing_control_v1 | 1 | destroy | 所有権を直ちに解放し、次の commit に vsync を予約 |

クライアントは対象の surface について control を一つだけ作り、ヒントを設定してから
`wl_surface.commit` する。surface が先に消えると control は無効になり、以後の操作は何もしない。
切断時も surface から独立した台帳は残らない。破棄直後に再作成でき、次の commit までに再設定した値が優先する。

`crate::protocols::tearing_control::wants_async(&WlSurface) -> bool` は Smithay の適用済み状態だけを読む。
同期中の subsurface は子の commit をキャッシュし、実効的に同期を解く祖先の commit で反映する。
祖先が同期中なら子だけを desync にしても同じで、破棄によるリセットも同じ経路を通る。
async は tearing を許すというヒントで、TTY の[全画面表示での非同期フリップ判定](tty-immediate-vrr.md)に使う。出力の許可とフレームごとの適格性は別に確認する。nested と headless の提示には使わない。
