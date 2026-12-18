<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Wayland の tearing-control-v1

すべてのクライアントに公開する。`app/globals/timing.rs` で登録し、`protocols/tearing_control.rs` で次のリクエストを処理する。

| インターフェース | バージョン | リクエスト | 動作 |
| --- | --- | --- | --- |
| wp_tearing_control_manager_v1 | 1 | get_tearing_control | 同じ wl_surface に二つ目の control を作ろうとすると、manager が tearing_control_exists エラーを返す |
| wp_tearing_control_manager_v1 | 1 | destroy | 作成済みの control は引き続き有効 |
| wp_tearing_control_v1 | 1 | set_presentation_hint | 次のコミットで適用するヒントを vsync または async に設定する。デフォルトは vsync |
| wp_tearing_control_v1 | 1 | destroy | 所有権をすぐに解放し、次のコミットでヒントを vsync に戻す |

クライアントはサーフェスごとに control を一つだけ作り、ヒントを設定してから `wl_surface.commit` を呼ぶ。control は破棄直後に再作成できる。次のコミットまでにヒントを再設定すると、その値が優先される。

サーフェスを先に破棄すると control は無効になり、以後の操作は無視される。管理情報はサーフェスに紐づくため、切断後に残らない。

`crate::protocols::tearing_control::wants_async(&WlSurface) -> bool` は Smithay が適用した状態だけを参照する。同期モードのサブサーフェスでは子のコミットをキャッシュし、同期を実際に解除する祖先サーフェスのコミットで反映する。祖先が同期モードの間は、子だけを desync にしてもこの動作は変わらない。control の破棄によるヒントのリセットも同じタイミングで反映する。

async はティアリングを許可するヒントで、TTY の[全画面表示での非同期フリップ判定](tty-immediate-vrr.md)に使う。出力でティアリングが許可されているか、各フレームが条件を満たすかは別途確認する。nested と headless では表示にこのヒントを使わない。

`[vrr]` の `force_tearing_for` に一致するアプリでは、TTY はヒントの値にかかわらずティアリングを許可する。プロトコル上のヒントの値や適用時期は変わらない。
