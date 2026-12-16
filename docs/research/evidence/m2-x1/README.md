# X1 スパイク: headless sway の仮想の装置で e2e の入力を入れる(M2 段階 0、2026-10-04)

計画 `docs/design/m2-plan.md` の段階 0 の X1 の出典。判定は計画の 14 章。

- 本体は `target/m2-x1/`(ワークスペースの外の単独の cargo プロジェクト)。この節のファイルはその写し: `run.sh`(シナリオ s1–s7)、`probe/`(`inject` の役が仮想の装置を作って手順を流し、`window` の役が `wl_seat`、`wl_pointer`、`wl_keyboard` の事象と受けた keymap を記録する xdg_toplevel)、`out/` の小さい結果(打った文字、`get_inputs` と `get_seats`、`get_tree`)。wire の記録と keymap のファイルは大きいので写していない。
- 環境: headless sway 1.12、1920x1080、スケール 1.5(論理 1280x720)。HOME と XDG の全部を `target/m2-x1/sb-*` の砂箱に、専用のセッションバス。全プロセスを環境を空にして起動。e2e のロックと `gpu-0.lock` を持ち、`capped.sh` の下。プローブは sway の絶対パスのソケットにだけ、`SO_PEERCRED` の pid が自分の起動した sway のときだけつなぐ(P5 の `host_input` と同じ守り)。uinput、wtype は使わない。

## 判定

sway の `zwlr_virtual_pointer_v1`(v2)と `zwp_virtual_keyboard_v1`(v1)で e2e の入力を入れられる。代わりの受け手の窓では入力の確かめがすべて通った。ネストの kokeWM(M1b のバイナリ)は、ホストの `wl_seat` を bind しないので何も受けない(s5)。これが A10 の「赤」で、A9 が先に要る。

## 分かったこと

1. **seat の capability**: headless sway の最初は 0。仮想のポインタで 1、仮想のキーボードで 3。キーボードの bit は keymap の前、作った時点で出る。
2. **装置が窓より先(s1)**: 窓は map の直後に keymap、repeat_info 25/600、`wl_keyboard.enter`、modifiers を受け、バッファの commit で `wl_pointer.enter` を受ける。ポインタの最初の位置は任意(surface 座標 100,100)なので、試験はまず絶対位置へ動かす。
3. **窓が装置より先(s2)**: capability が来て窓が `get_pointer` / `get_keyboard` すると、sway はすぐ enter(と keymap)を送る。遅れて来た装置も、クライアントが capability の変化に応じれば使える。
4. **装置を消すと `leave` が 2 回**: 同じ surface に serial の違う leave が 2 つ来てから capability が下がる(ポインタもキーボードも)。A9 の leave は 2 回目を許すこと。
5. **ポインタの座標**: `motion_absolute` は論理座標のレイアウトの箱に写る。extent を 1280·256 × 720·256 にすると 1/256 px まで一致(640.5, 360.25)。button(272)はそのまま。`axis_source(wheel)` と `axis_discrete(.., 15n, n)` は v8 のクライアントに `axis_value120` = 120n と `axis` = 15n で届く。各要求は `frame` つき。
6. **keycode**: evdev の値がそのまま通る(+8 しない)。クライアントの `time` もそのまま。
7. **keymap は仮想のキーボードのもの**: dvorak を上げると受け手は dvorak(内容は同じ、詰めた形で直列化)。同じ keycode で foot は us なら `hJkl`、dvorak なら `dHtn` を打った。新しい keymap の要求はすぐフォーカスのクライアントへ。仮想のキーボードが 2 つで交互に打つと、切り替わるたびに keymap と modifiers が送り直される(s6)。
8. **modifiers はキーから導かれない**: Shift のキーだけでは `wl_keyboard.modifiers` が出ず、foot は小文字の `h`。Shift のキーと明示の `modifiers(1,0,0,0)` で `J`。
9. **keymap の前のキーはプロトコルのエラー**("Cannot send a keypress before defining a keymap")で、注入側の接続が切られる。
10. **ネストの kokeWM(s5)**: 起動(READY)し、sway はその窓をフォーカスのコンテナ(0,0 1280x720)と報告する。ホストが bind するのは `wl_output`、`wl_compositor`、`xdg_wm_base`、`zwp_linux_dmabuf_v1`、`wp_fractional_scale_manager_v1`、`wp_viewporter`、`zxdg_decoration_manager_v1` だけで、`wl_pointer` / `wl_keyboard` の事象は 1 つもない。

## A10 が使うもの

- **クライアントと守り**: `testkit::host_input` は試験のプロセスの中の Rust の wayland-client で、sway の `zwlr_virtual_pointer_manager_v1`(v2)と `zwp_virtual_keyboard_manager_v1`(v1)を使う。wayland-protocols-wlr と wayland-protocols-misc の client の feature を dev-dependencies と check-deps に足す。P5 の `host_input::connect` の守りを通してつなぐ。
- **装置の寿命**: HeadlessSway ごとに仮想のポインタとキーボードを 1 つずつ、kokeWM を起動する前に作り、キーボードを作ったらすぐ keymap を送る。接続は試験の間ずっと開けておく(閉じると装置が消える)。keymap の揺れ(7)を避けるため、仮想のキーボードは 1 つだけ。
- **keymap**: xkbcommon の crate で作った素の `us`。kokeWM はホストの keymap を捨て、生の evdev の値を自分の xkb の設定で読む(計画 4.10)ので、この keymap は sway に直接つながるクライアント(X3 の foot など)にだけ効く。
- **`key_combo`**: evdev の値を送り、修飾キーには同じ keymap の xkb_state から取った mask の `modifiers` を添える。
- **`pointer_at` と `click`**: extent をレイアウトの大きさ ×256 にした `motion_absolute`。ホストの surface 座標はレイアウトの点から窓の矩形(`get_tree`。ハーネスの設定では 0,0)を引いたもの。事象ごとに `frame`、ホイールは `axis_discrete`。
- **同期**: 手順ごとに注入側で `wl_display.sync` し、kokeWM の観測を期限で待つ(sleep しない)。
- **前提(A9)**: `wl_seat` v8 を bind し、capability の変化(遅れて来るもの、消えるものも)でポインタとキーボードを作り、`leave` を冪等にする。遅れて来る装置と 2 回の leave に e2e を 1 つずつ。

## 安全

- 前後のプロセスとソケットの指紋(`out/fingerprint-*.txt`。ユーザーの pid を含むので写していない)は同じ。P5 の `desktop-fingerprint.sh` は、ユーザーのセッションバスと systemd のユーザーマネージャに問い合わせるので、このスパイクでは使っていない。
- 1 回、環境を空にしないシェルから `target/e2e-subject/debug/kokewm --help` を実行した。引数を断って、バックエンドもソケットも開く前に終わった。以後の kokewm の実行はすべて専用の sway の中。
- 砂箱とビルドの場所(`target/worker-m2-x1`)は消した。`run.sh` を回し直すには先に `probe/` をそこへビルドする。
