# M2 実装計画(草案、第 1 版)

設計書 `architecture-proposal.md` §8 の M2「日常運用ゲート」を、実装できる粒度に落とした計画の草案。M1a(`m1a-plan.md`)と M1b(`m1b-plan.md`)の上に作る。下敷きは 4 本の調査(`target/m2-plan/research-code.md`、`research-smithay.md`、`research-design.md`、`research-prior.md`)。

- 作成: 2026-10-03(planner。読むだけで作った。追跡されたファイルは変えていない)。
- 第 1 版(2026-10-03): 4 観点のレビュー(事実と実現性、範囲と順序と見積り、設計、危険とセッション)を源で確かめて反映した。採らなかったものと理由は 13 章。第 0 版は `m2-plan-draft-v0.md`。
- 前提の状態: ブランチ `m1b`、HEAD 7fea22b。M1b の段階 5(S4 の解析、tty_report の 2 回目の直し、ADR-008 の文、証拠 `docs/research/evidence/m1b-s4/`)は作業ツリーに未コミット。M1b の判定は go(m1b-plan 14.8)。M1a / M1b の完了の文書と ADR のステータスは、ユーザーの指示で後に回してある(`target/m1a-completion-pending.md`)。Codex は 2026-10-05 20:37 まで使えない(レビューは Claude レビュー班)。

パスの略: `SU/` = `~/.cargo/git/checkouts/smithay-312425d48e59d8c8/928d4a9/`、`KW/` = `~/git/kokeWM/`、`WF` = `~/.config/wayfire.ini`。

## 0. 要約

- M2 は「Wayfire から乗り換えて、普段の作業が**半日以上**できる」ことの関門。範囲は設計書 §8 の 6 つの群(基盤、描画と同期のプロトコル、その他のプロトコル、復帰、C# のポリシー、IME)と、M1a / M1b からの持ち越し。
- 今の kokeWM は**描画と提示の土台に、置き場だけの WM が載ったもの**。全出力で 1 つの `VkRenderer`、出力ごとの `OutputRenderState` と presenter、正確な `Scale120`、無効化、census は揃っている。WM の側は 1 出力、装置のない seat、`Cascade` と map 順の重なり、popup なし、入力なし、設定と IPC なし。
- Smithay 928d4a9 は M2 のプロトコルをほぼすべて持つ。**自前で書く**のは: IME のシェル(text-input-v3、input-method-v2、VK)、ext-idle-notify(Smithay のものは Display の型のループハンドルが要り、kokeWM では作れない)、複数出力の KMS の調停(`DrmOutputManager` は合わず、装置全体の TEST もない)、xcursor のキャッシュ、SSD、libinput の装置の設定、バインドのリピート、hotplug の束ね、DPMS と起床、session-lock の描画と方針、drm-syncobj の acquire の blocker、satellite の起動と X のソケット。**Smithay の patch は要らない見込み**だったが、F4 の後に当て始め、M2 の終わりで 4 つの項目になった(2026-10-05 と 2026-10-07 のユーザーの決定。15.6 の F4、15.9、15.10、ADR-002 の追記。`third_party/smithay` に 928d4a9 と kokeWM の patch を置き、`[patch]` で使う)。
- 段階(早く操作でき、早く実機で確かめられる順):
  - 0 準備とスパイク(im-v2 の煙もここ)→ 1 **操作の芯**(ネスト。`Outputs` の表、2 出力の Fixture、koke-timing の純粋部を先に)→ 2 **TTY と複数出力**(出力の構成の経路を 1 回で作る)→ **S5a**(短い TTY の確認)→ 3 日常のプロトコルと周辺プロセス → **S5** → 5 出力の実行中の変更と復帰 → **S6a** → **S6b** → **U4** → 8 受け入れ。
  - 並行の列: F(フレームと同期。B1 の後から)、6 C# のポリシー(段階 1 の後から)、7 IME(I1 は段階 1 の間から)。
- **ネストのホストの入力を転送する**(決めること 1)。Mod は Super で、ホストに keyboard-shortcuts-inhibit を求める。headless sway に仮想の装置を注入すれば、seat、フォーカス、grab、本物の fcitx5-skk まで e2e で確かめられる。
- 新しい crate: `koke-timing`(L0)、`koke-policy`(契約の区分。契約、FloatingPolicy、wire)、`koke-ipc`(契約の区分)、bin `kokectl`。C# は `policy/`。新しい外部の依存は xcursor、toml、serde、serde_json、prost(と dev の prost-build)。zbus と smithay-drm-extras は入れない。
- ユーザーのセッション: U3(ネスト、任意、20–30 分)、S5a(TTY、20–30 分)、S5(TTY、60–75 分)、U3b(ネストの IME、任意、15 分)、S6a(TTY、60–75 分)、S6b(TTY、45–60 分)、U4(日常の試用、半日以上)。
- 見積り: 集中作業 16.25–22 週 + 予備 0.5–1.5 週。エージェントは暦で 7–12 日と、セッション、試用、回答の待ち。

## 1. 前提

### 1.1 既にあるもの(コードで確かめた。research-code)

| 部品 | 状態 | M2 で足すもの |
|---|---|---|
| `app::State` | 出力は 1 つ(`output`、`output_frame`、`app/mod.rs:70-99`)。`Cascade` と map 順の `stacking` | 出力の表 `Outputs`、`app::globals`(4.6)、窓の状態は `wm` |
| seat(`app/seat.rs`) | 装置のない `wl_seat`。フォーカスの型は `WlSurface`。選択は捨て、DnD は取り消す | キーボード(xkb、repeat)とポインタ、ヒットテスト、フォーカス、選択と DnD |
| xdg-shell(`app/xdg_shell.rs`) | toplevel の一生、最初の configure、fullscreen、(un)maximize の返事。popup / grab / reposition は空 | popup、move / resize、最大化、最小化、min / max size、activated |
| 出力(`output/`) | 出力ごとの `OutputRenderState`、`OutputPresenter`、`DrmPresenter`、`ColorSwitch` | `DesiredOutputs`、`OutputConfigurator`、電源、`InvalidateReason::{PowerOn, HeadsChanged, Woke}` |
| backend::tty | 1 コネクタ、`StartState::AllOff`、libseat、`VtSwitch`、`VblankClock`、EDID は HDR のブロックだけ、色の書き込みは自前の TEST_ONLY を持つ(`backend/tty/kms.rs:311-314`) | heads の走査と EDID の識別、libinput、udev の事実の報告 |
| backend::nested | ホストの `wl_seat` を bind しない(ADR-013 決定 3)、`HostFrameClock`、`follow_host` | ホストの入力の転送、ホストへの shortcuts-inhibit |
| app::tty | `TtyApp` が 1 出力の組を持つ。`--exit-after` が必須。ループのデータは `TtyApp`(`app/tty.rs:171`)、Display は `Display<State>`(`app/runtime.rs:52`) | 出力ごとの組の表、`BackendControl`、VT と終了のバインド |
| elements | `SceneSnapshot { windows, overlays, cursor }`、`ImageElement`、`OverlayCache`、単色 | 窓ごとの装飾と popup、layer、lock、IME の popup、DnD のアイコン、出力ごとのカーソル |
| koke-geom | `Scale120`、`OutputFrame`、辺ごとの丸め、`validate_layout` | `ScaleSelector`、`Scale120::from_f64_rounded`、`repack` |
| 同期 | implicit sync の `FenceBlocker`、`in_flight` が Smithay の `Buffer` を GPU の完了まで持つ(`app/in_flight.rs:9-24`) | drm-syncobj の acquire の blocker、M-FENCE-DEVICE |
| プロセス | `ClientLauncher`(posix_spawn、刈り取り、監督なし)、`ClientEnv` の許可リスト | `Supervisor`、`ClientCaps`、satellite、fcitx5、C# のホスト |
| census | app のキー、GPU、`kms.property_blob`、pause をまたぐ比較(1 出力) | `app.outputs`、popup、layer、カーソル、タイマ、ポリシー、IME。出力の集合が変わるときの基準線 |
| testkit / e2e | `Fixture`(1 出力、入力なし)、`TestClient`、`fake_wl_host`、`FakeKms`、headless sway の e2e(専用のバスはある) | 2 出力の Fixture、入力の注入、`Sandbox`、`FakePolicy`、`FakeUdev`、偽の satellite |
| 運用 | CLI だけ | `config.toml`、`outputs.toml`、kokectl |

### 1.2 Smithay 928d4a9 の事実(research-smithay とレビューで確かめた)

- プロトコルは `XxxState::new::<State>(dh)` と handler で足せる(`SU/src/wayland/dispatch2.rs:45-92`)。**例外は idle-notify**: `IdleNotifierState::<D>::new(dh, LoopHandle<'static, D>)` で、タイマは D を Display とループの両方の型として使う(`idle_notify/mod.rs:116-135, 205-225`)。kokeWM はループのデータが `TtyApp` / `NestedApp`、Display が `Display<State>` なので作れない(自前にする。3 の 30)。
- features は `backend_libinput` と `backend_udev` を足す。input、udev、wayland-protocols-misc / wlr、xkb、`CursorIcon` は `smithay::reexports` から使える。
- wl_compositor v6 は `CompositorState::new_v6`、`send_surface_state` は合成器が呼ぶ(`compositor/mod.rs:411-432, 689-715`)。
- **キーボード**:
  - `FilterResult` は `Forward` と `Intercept(T)` だけ(`input/keyboard/mod.rs:622-627`)。xkb は filter の前に進む。後で流す道は `input_forward` だけで、流す時点の修飾子を送る(`:1151-1183`)。保留して後で流すと Shift が落ちる。
  - 別の源がすでに押しているキーの press は飲まれ、filter も forward もない(`:296-313, 1072-1076`)。
  - Smithay の VK は filter、grab、押下の台帳を通らず、キーのたびに VK の keymap をフォーカスへ送る(`wayland/virtual_keyboard/virtual_keyboard_handle.rs:92-123`)。
  - `Keycode` は evdev + 8(`backend/libinput/mod.rs:114-116`)。VK とホストの `wl_keyboard` は evdev の値。
  - キーボードの grab の枠は 1 つ。Smithay の IM の grab は xdg_popup の grab に置き換わる(`input_method_handle.rs:276-283`)。2 つ目の IM で状態が壊れる。キーボードのない seat で IM / VK は panic する(`input_method/mod.rs:208`)。
  - `PopupKeyboardGrab` はフォーカスの移動と grab の終わりを自分の `input` の中でしか見ない(`desktop/wayland/popup/grab.rs:441-462`)。`grab_popup` はフォーカスを動かさない(anvil は `set_focus` と `set_grab` を自分で呼ぶ。`anvil/src/shell/xdg.rs:410-411`)。
  - キーのリピートはクライアント側だけ(`wayland/seat/keyboard.rs:76`)。
- shortcuts-inhibit の global にはフィルタがない(`keyboard_shortcuts_inhibit/mod.rs:72`)。有効にするかは合成器が決める(`:238-249`)。
- fifo と commit-timing は合成器が signal する。再描画がなければ FIFO のクライアントは止まる。drm-syncobj の acquire の blocker は手で入れる。release は `Buffer` の最後の clone で signal。`supports_syncobj_eventfd` がある(`drm_syncobj/mod.rs:71-78`)。
- session-lock はプロトコルだけ。クライアントが死ぬと locked のまま。
- **KMS**:
  - `DrmOutputManager::initialize_output` は 1 つの `&mut R` を取り、新しい CRTC が断られると他の CRTC をその renderer で描き直す(`backend/drm/output.rs:313-330, 395-405`)。kokeWM の `OutputRenderer` は 1 出力の `OutputScene` を借りる(`KW/crates/kokewm-core/src/vk_smithay/view.rs:31-43`)ので、他の出力を違う場面で描くことになる。使わない。
  - TEST は面ごとの `test_state` だけで(`surface/atomic.rs:694`)、装置全体の TEST はない(m1b-plan:411 と同じ結論)。`DrmCompositor::new` は最初のバッファを ALLOW_MODESET の TEST_ONLY で試す。
  - `reset_state` は `pending_frame` を消さず(`compositor/mod.rs:2534-2538`)、`queue_frame` は保留がある間は出さない(`:2464-2470`)。`clear()` は消す(`:4085-4097`)。
  - `DrmDevice::activate(true)` は全コネクタを外す(`device/mod.rs:437-438`。kokeWM は `backend/tty/kms.rs:231, 242` で呼ぶ)。
- libseat の Disable は kokeWM の callback の前に ack 済み(`session/libseat.rs:226-229`)。libinput は session に合わせて suspend / resume。
- `LayerMap::arrange` と xdg-output は論理サイズを `round(mode / scale)` にする(koke-geom の丸めと一致)。
- 無いもの: xcursor、SSD、libinput の装置の設定、wlr-output-management / power、xdg-foreign v1、logind、X11 のソケットの公開 API(`xwayland/x11_sockets.rs` は `pub(crate)`、MIT)。

### 1.3 ユーザーの環境の事実

- 出力: HDMI-A-2(AV アンプ、1920x1080@60、(0, 360)、信号を失うと HPD が揺れる)、DP-2(27M2V、3840x2160@143.998、PREFERRED は 60 Hz、(1920, 0)、HDR10)、DP-4(1920x1080@60、(4480, 360))。位置とモードは `~/.config/kanshi/config` と WF にある。**スケール(DP-2 は 1.5、他は 1.0)と VRR(DP-2 だけ)は WF の `[output:*]` から**(kanshi にスケールはない)。transform はどれも normal。
- キーボード: xkb `jp`、`pc105`、リピート 400 ms / 40 Hz。`transaction_timeout` 100 ms、primary selection は無効、xdg-activation は 30 秒 + focus-steal-prevent。
- **WF のバインド**: Super+Enter で alacritty、Super+R で `wofi --show drun`、Super+Shift+Enter で `wofi --show run`、Super+F で dolphin、Super+Shift+Esc で lock、Super+Q と Alt+F4 で閉じる、Alt+Tab で切り替え、Alt+Esc で fast-switcher、Super+O / Shift+Super+O で次の出力へフォーカス / 窓、Super+Up / Super+Down で最大化 / 戻す(grid)、Alt+Super+F で fullscreen、Super+左 / 右ドラッグで移動 / リサイズ、Ctrl+Super+矢印で出力ごとの 4×3 の workspace(vswitch)、Super+E で expo、Ctrl+Alt+BackSpace で Wayfire を終える。shortcuts-inhibit の plugin を読み込み(`break_grab = none`)。`preferred_decoration_mode = client`。idle は `dpms_timeout = 2700` と `disable_on_fullscreen`。swayidle と `dbus_update` は注釈で消してある(WF:43-44)。カーソルのテーマは `default`(Adwaita を継ぐ)。
- IME: fcitx5 5.1.22 + **fcitx5-skk**(自分の規則、辞書は `/usr/share/skk/SKK-JISYO.*`)。学習は `~/.local/share/fcitx5/skk/user.dict`(110 KB、毎日書かれる)。**mozc は入っていない**。Wayfire では input-method-v1。im-v2 は日常で使ったことがない。
- autostart: wf-shell、kanshi、fcitx5、polkit-gnome、xdg-desktop-portal-wlr、thunderbird、vesktop、slack、vrcx。
- **Wayfire で動いているもの**: firefox、thunderbird、steam、Electron のアプリ(1 つしか起動できないもの)、portal(wayland-1 に結びつく)。systemd のユーザーの環境は `WAYLAND_DISPLAY=wayland-1`、`XDG_CURRENT_DESKTOP=Wayfire:wlroots`。portal の設定は `portals.conf`(default=wlr)と `Wayfire:wlroots-portals.conf`(default=kde)。
- **危ないもの**: `/dev/uinput` はユーザーが書ける(試験の uinput の装置は Wayfire に現れる)。`/tmp/.X11-unix/X20`(wayvr)はロックのファイルなしで生きていて、Wayfire の `:0` はロックもソケットのファイルもない。WiVRn が sleep を block する inhibitor を持つ。Flatpak のアプリは入っていない。
- 入っているもの: foot、alacritty、gtk4-demos、firefox 156、chromium 153、qt6、dolphin、thunar、mpv、vkcube、steam、wl-clipboard、cliphist、swaylock、swayidle、waybar、mako、wofi、swaybg、xterm、xeyes、xdpyinfo、sway 1.12(wlroots 0.20 に text-input-v3、input-method-v2、VK、input popup、virtual pointer がある)。
- 道具: dotnet SDK 8 と 10、protoc 36.1、NuGet のキャッシュに xunit と Test.Sdk。**Google.Protobuf はない**(決めること 3)。crate のキャッシュに toml、serde、serde_json、prost、prost-build(と petgraph、multimap、prettyplease)、xcursor、udev、input。

### 1.4 先行例から採るもの(research-prior。考えだけ。GPL のコードは写さない)

- 入力: VT の切り替えをどのバインドより先に(Wayfire)。照合は translated → raw → keycode(sway)。バインドのフラグ(niri、Hyprland)。入力の保留は生の事象で(river)。
- 設定の再読込: 全部検証してから入れ替え、最後の良い設定を残す(niri #4515)。symlink を追う(niri #2658)。
- マウスルック: 制約はモーションの処理の**前**に有効化(cosmic-comp #2255)。
- カーソル: (形, px) の遅延キャッシュと追い出し。
- satellite: niri の方式(起動時に X のソケット、最初の接続で `-listenfd`)。
- ポリシー: 同期の決定点は少なく、期限と代わりの答え(river、Wayfire の 100 ms)。命令はトランザクションで(Wayfire の txn、river)。全状態の後に差分、ID の再利用なし。監督は 20 秒に 5 回まで(KWin)。
- 出力: EDID で識別。消してから点ける。全部消えたときの置き場。外部の管理者を再読込で上書きしない(niri #676)。wlroots / niri の「全体で 1 回の TEST_ONLY」は Smithay ではできない(1.2)ので、出力ごとに試して戻す。
- 復帰: 検査してから。DP の deep sleep は抜去に見える。
- session-lock: 出力ごとの cover、クライアントが死んでも cover のまま(Wayfire)。

### 1.5 設計書と作ったものの食い違い(research-design の C1–C17)の扱い

| 番号 | 食い違い | この計画の扱い |
|---|---|---|
| C1 | `RepaintScheduler` に対し、2 つの純粋な時計 | koke-timing の `FrameClock` に 2 つを移す(段階 1 の F1a) |
| C2 | `PresentRequest` / `presented()` / `DeviceLost` に対し `present(r, &[E], Commit)` | `present` は変えない。presentation は app が出す(F2)。DeviceLost は入れない |
| C3 | `OutputConfigurator` がない。色は `ColorSwitch` | app の `DesiredOutputs` を唯一の源に、`plan` を KMS / 色 / 並べ直し / 電源に分ける(O1)。色は `HdrDriver` |
| C4 | TTY は 1 出力、AllOff、入力なし | 複数出力、入力、終了のバインド(B4、B5) |
| C5 | census のキーと 2 出力の試験の基盤がない | キーを足し、2 出力の Fixture(A0)と L3(B6) |
| C6 | 設計書の「ポリシーは同期、期限は M7+」 | ADR-018 で直す |
| C7 | UI の木と SDK の範囲 | `.proto` に場所を予約するだけ |
| C8 | `VkTexture` は `!Send` | カーソルは `ImageElement` |
| C9 | IME の fork か、Smithay の IME の State を作らないか | 後者。VK も自前(3 の 4) |
| C10 | ネストのドラッグでスケールが跳ぶ | `ScaleSelector` のヒステリシス(移動の間も一歩ごとに選び直す。2026-10-07) |
| C11 | EDID は HDR のブロックだけ | 識別まで広げる(O2a) |
| C12 | DPMS の引き金がない | 組み込みの idle の DPMS(WF と同じ)と `kokectl output … power` |
| C13 | 環境の import が M3 | 子の環境は M2。systemd / D-Bus への import は設定で入れる(既定は切。3 の 37) |
| C14、C15 | 直接スキャンアウトと scanout の tranche | M5。§8 の dmabuf feedback は M1a の既定の feedback で満たす |
| C16 | ネストの開発の範囲 | 入力の転送は入れる。ホストの explicit sync、複数の窓は入れない |
| C17 | M1b の残り | P0 で M1b の段階 5 をコミットしてから始める |

## 2. 目標と完了条件

### 2.1 完了条件(設計書 §8 を測れる形に)

1. **日本語入力**: fcitx5-skk で foot、GTK4、GTK3(thunderbird)、Qt6(dolphin)、Chromium、Firefox に入力でき、候補の窓が 1.5 と 1.0 の出力で正しく出る。「再変換」の読み方は決めること 8。IME が有効な間にポップアップメニューが動き、閉じた後もキーが IM に届く。fcitx5 の再起動で入力が戻る。押しっぱなしのキーが残らない。
   - 自動: Relay と KeyRouter の表、偽の IM、e2e(Sandbox の中の fcitx5-skk が foot に「日本語」を確定)。実機: S6b(使い捨てのプロファイルと試験のページ)。
2. **VK の判定試験** (a)(b)(c)(設計書 §6.1)を、自前の VK で通す(3 の 4)。閾値: (a) IM の VK のキーでクライアントへ keymap が 0 回(grab の開始と本当の変更を除く)、(b) press の直後にフォーカスを移しても、どのクライアントにも対のない press が残らず Smithay の押下の集合が空に戻る、(c) fcitx5 のレイアウトの切り替えを含めて、クライアントへの keymap は seat の変更の分だけ。偽の IM と本物の fcitx5 で。
3. **復帰**: VT、suspend、hotplug、DPMS のそれぞれから 10 回戻った後、台帳が基準線、全出力が描き、全ウィンドウが到達可能。
   - 自動: 偽物の上で各 100 回(L2)、DPMS と出力の増減は L3 でも。実機: S6a(VT 12、suspend 10、DPMS 20、hotplug 12)。
   - hotplug の実機は、2026-10-07 のユーザーの指示(端子が傷むので、ケーブルの抜き差しは 1 回)で、DP-4 の電源ボタン 3 回、AV アンプ(HDMI-A-2)の入り切り 2 回、DP-4 のケーブルの抜き差し 1 回になった(7.5 の s6-hotplug、15.10)。この基準の hotplug の実機の部分は、この 6 回で判定する。
4. **クリップボードマネージャ**: cliphist が選択を記録し、元のクライアントが終わった後も貼れる。自動: e2e。実機: S5。
5. **マウスルック**: ネイティブの Wayland のゲームで(決めること 9)。自動: 試験のクライアント。X のゲームは記録だけ。
6. **混在スケール**: 3 枚の境目に隙間も重なりもない。スケール変更の churn で台帳、隙間、到達可能。
   - 自動: L3 のゴールデン(1.0 / 1.25 / 1.5 / 1.75 / 2.0、2 出力の境目。transform 90 は削る順の先頭寄り)、L2 の churn 1000 回、L3 の churn 100 回。実機: S5 の目視、S6a の churn。
7. **HDR の持続**: kokectl で切り替え、`outputs.toml` に保存し、再起動で戻る。DP-2 の HDR は 60 Hz まで(60 Hz を超えると規則で断る。M5 の DSC まで)。自動: L2。実機: S6a。
8. **日常**: U4 で半日以上、Wayfire に戻らずに普段の作業ができる(キャプチャ、画面共有、タスクバーは M3 / M6)。15 分ごとの census で、台帳が説明できない増え方をしない。
9. ADR-017–020(10 章)、既存の ADR の追記、docs を実装に合わせる。

### 2.2 段階ごとの関門

| 段階 | 使えること | 確かめ方 |
|---|---|---|
| 1 操作の芯 | ネストで: キーとポインタ、クリックでフォーカスと前面、Mod+ドラッグ / SSD / クライアントの要求で移動とリサイズ、最大化、メニュー、カーソル、既定のバインド、設定の再読込、1 出力の fractional-scale | e2e、任意の U3 |
| 2 TTY と複数出力 | TTY で 3 出力(`outputs.toml`、混在スケール、くっきり)、キーボードとマウス、VT と終了のバインド。`--exit-after` なし | L3 の隙間、FakeKms の L2、S5a |
| 3 日常のプロトコル | waybar と mako、swaylock、cliphist、xterm(satellite)、マウスルック、xdg-activation、DnD、kokectl の骨 | e2e、S5 |
| F フレームと同期 | presentation-time、fifo / commit-timing、drm-syncobj、出力が消えている間も FIFO のクライアントが止まらない | L0 / L2、e2e、S6a の s6-media |
| 5 出力と復帰 | 実行中のスケールと HDR、`--save`、hotplug、DPMS、suspend からの復帰 | L2 の 100 回、S6a |
| 6 C# | C# の既定のポリシーが主、落ちると窓が動かずに FloatingPolicy へ、戻ると全状態 | 適合試験、FakePolicy、e2e、S6b |
| 7 IME | fcitx5-skk で日本語、IME 中のポップアップ、VK の判定、再起動 | e2e、U3b、S6b |

### 2.3 止める点

- **X2(C# の wire)**: Google.Protobuf が手に入らない、または往復の p99 が 20 ms を超えるなら聞く。
- **X3(段階 0。headless sway の中の fcitx5 の im-v2)**: 確定できない、またはリピートと修飾子が壊れるなら、段階 7 の前に聞く(im-v1 のバックエンドを先にするか)。
- **複数出力の KMS**: S5a で 3 出力が自前の調停と戻しで立たない(帯域、PLL)なら聞く。
- **VK の判定**: 自前の VK で 2.1 の閾値に届かないなら聞く。
- **期限**: 段階ごとに見積りの上限の 1.5 倍を超えたら知らせる。予備(9 章)を使うときも知らせる。削る順: W5 の同じ命令の試験 → transform 90 のゴールデン → kokectl の余分な命令 → SDK の record の初期化子 → SSD のボタン → DnD のアイコン → workspace。
- **安全**: `desktop-fingerprint.sh` の前後で差が出たら、その場で止める(6.5)。

## 3. この計画で裁定したこと

**入力**
1. **入力は自前の `InputEvent` に揃える**。libinput、ネストのホスト、testkit が同じ `app::input::handle` を通る。ネストだけの事象は持たない(`KeyboardReset { held }`、`PointerLeft` のような一般の形)。出力の ID は `input` か koke-geom の型。向きは `input` ← backend ← app。
2. **キーの経路**:
   - 緊急の組を keycode と今の修飾子で最初に見る。
   - ポリシーの `Callback` のバインドの答えを待つ間は、生の `InputEvent`(キーとボタン。モーションはまとめる)を `KeyboardHandle::input` の**前**の `HoldQueue` に保留し(64 件、期限まで)、答えか期限で順に普通の経路へ流す(Smithay の xkb が保留の前に進むと修飾子が壊れるため。1.2)。`KeyRoute::Hold` は作らない。
   - filter の中の `KeyRouter::route`: 0 装置の振り分け → 1 緊急 → 2 バインド → 3 shortcuts-inhibit → 4 IM の grab → 5 クライアント。段 4 は「im-v2 のシェルに生きた grab があり、今のフォーカスで IM が有効」のとき。lock 中は段 4 を飛ばす。
   - KeyRouter の台帳は**段 1、2、4 が飲んだ press だけ**(その release も飲む)。クライアントへ流した press は Smithay の持ち物(`forwarded_pressed_keys`、`enter` の keys)で、写さない。合成の release は IM の grab にだけ送る。session の activate とネストのホストの leave の release は `KeyboardHandle::input(Released)` で流す。Smithay を迂回して `wl_keyboard` を書かない。台帳を設計書の `ime` から `input` へ移したことは ADR-017 に書く。
3. **IM の grab は Smithay の grab の枠に入れない**。段 4 で KeyRouter が奪い、自前の im-v2 のシェルに送る。Smithay の IME の State は作らない。popup の grab は kokeWM が `set_focus` → `set_grab` を呼び、`popup_done` と popup の破棄で grab を外して元のフォーカスに戻す(段 4 が奪ったキーは `PopupKeyboardGrab::input` を通らないため)。
4. **VK は自前の `zwp_virtual_keyboard_v1`**(計画の本線。設計書 §6.1 の「Smithay の VK を使い、落ちたらソフトフォーク」を替える)。
   - IM の VK のキーで、seat がすでにその keycode を押している(物理の press が IM へ行った)もの: KeyRouter の台帳に記録して `input_forward`(xkb は物理の press で進んでいて、popup の grab も通る)。**X3 で直した(14.4)**: 分けるのは VK の press のときだけで、VK の release はその press と同じ先へ、press のない VK の release は捨てる。
   - IM の VK のそれ以外のキーと、他の VK(wtype など): `input_from_source(Auxiliary)`。
   - VK の keymap は当てない。keycode は seat の keymap で読み、違う keymap は 1 回 WARN(wtype の独自の keymap は M2 では効かない)。VK が消えたら `release_source`。
5. **照合とバインドの層**: translated → raw(level 0)→ keycode。IME のキーは既定で結ばない。修飾子だけのバインドは作らない。リピートは自前のタイマ。
   - 層: 緊急(固定)> 設定(起動、終了、lock、再読込、VT、音量と明るさ)> ポリシー(窓の操作)。ぶつかるポリシーの宣言は理由つきで断る。
   - 1 つの `BindingSpec::parse`(`Mod` を解く)を設定とポリシーの両方で使う。
   - `BindingDecl` は宣言の動作(フォーカスした窓への `Command`。Rust がその場で実行)か `Callback(id)`(往復と保留が要る)を持つ。C# が止まっている間、C# だけのキーは飲んで何もしない。
6. **Mod キー**: TTY は Super。ネストも Super で、kokeWM の窓にホストの keyboard-shortcuts-inhibit を求める(WF は plugin を読み込んでいる)。inhibitor が効かないホストでは Alt にし、ホストの組(Alt+Tab、Alt+Esc、Alt+F4、Ctrl+Alt+BackSpace)を避ける拒否リストで試す。
7. **lock 中**: seat のフォーカスを lock の surface か cover に固定する。ポリシーのフォーカスの変化は `wm::Focus` に記録して解除で当てる。activation は解除まで遅らせる。IM の段を飛ばし IM を deactivate する。VT の緊急の組は効き、終了は効かない。
8. **キーボードを失わない**: キーボードはどの IM / VK の global より先に足し、外さない。起動時に keymap が作れなければ既定の keymap、再読込の失敗は前の keymap のまま。

**WM とポリシー**
9. **契約は `koke-policy`(契約の区分)**。唯一のスキーマは `.proto`(`proto/kokewm/policy/v1/`)。Rust の DTO は `contract`(prost を見ない)、`wire` だけが prost を見て、変換は `..` なしで分解する(フィールドを足すと型検査で落ちる)。全変種の往復の proptest。要求は相対の `budget_ms` を送る(内部の時刻を wire に出さない)。
   - 同期の決定点は 3 つ: 新しい窓の配置(pre-map)、`Callback` のバインド、activation。**対話の移動とリサイズはすぐ始め**(ドラッグの追従は Rust。設計書 §6.11)、ポリシーには通知し、取り消しと補正は命令で受ける。
10. **`wm` は領域の操作だけを出す**(`WmOp::{Place(WindowId, Rect<f64, GlobalLogical>), Focus, Raise, …}` と領域のスナップショット)。`app::policy::bridge` が唯一の変換の場所(`PolicyWindowId` ↔ `WindowId`、契約の `Rect` ↔ koke-geom、`Checked` → `WmOp`)。往復の proptest。
11. **代わりの答えは `Failover<P: PolicyPort>` が 1 か所で持つ**(app::policy。FloatingPolicy、健康、手動の退避、期限切れ)。`request()` のときに同じスナップショットで FloatingPolicy の答えを計算して seq と一緒に持ち、期限で当てる。`InProcess` と `Remote` は運ぶだけ。`Arbiter` は seq と期限だけ。
12. **FloatingPolicy は新しい要求にだけ答え、今ある窓を並べ替えない**(切り替えで画面が動かない)。持つのは対話の一時の状態(Alt+Tab の巡回)だけで、引き継ぎで消す。窓の巡回は最小化とポリシーで隠した窓も含め、選ぶと見せる。既定は付録 A。
13. **窓の状態**: `hidden_by_policy` と `minimized` を分け、`World` に両方を出す。到達可能 = マップ済みで、見えるか巡回で出せて、ある点いた出力と 32 × 32 論理 px 以上交わる。抜去では Rust がクランプして `WindowChanged { reason: Rehomed }` を出し、`home: (HeadIdentity, Rect)` を事実として `WindowInfo` に残す。戻すのはポリシー(FloatingPolicy は `home` から戻す)。
14. **`wm::txn`(純粋)**: 大きさを変える命令の束(最大化、大きさのある `Place`、SSD の切り替え)は、関わる窓の ack と commit、または 100 ms(WF の `transaction_timeout`)を待ってから、位置と重なりと一緒に当てる。大きさを変えない移動と重なりはすぐ当てる。
15. **フォーカス**: `wm::Focus` はポリシーの窓のフォーカスだけ。キーボードの持ち主は純粋な `app::focus::effective(lock, exclusive_layers, popup_grab, wm_focus)` が決め、app が Smithay に渡す。`World` は `window_focus` と `keyboard_owner_kind` を出す。Smithay のフォーカスの型は `WlSurface` のまま。`desktop::Space` は使わない。窓の位置は f64 の `GlobalLogical`。
16. **描く順とヒットテストの順を 1 つの関数から出す**: カーソル → lock → overlay の layer → IME の popup → fullscreen の窓 → top の layer → 窓(popup、装飾、surface)→ bottom → background。ヒットテストは `Hit::{Surface, Decoration(WindowId, Part)}` を返し、装飾ではポインタのフォーカスは None で app がボタンを扱う。
17. **移動とリサイズは自前の `PointerGrab`**。移動の間も一歩ごとに、窓の surface(subsurface と popup)を重なる出力へ enter / leave させ(ほかの配置と同じ)、窓の出力を `ScaleSelector`(1.5 倍のヒステリシス)で選び直し、変わればすぐ fractional / preferred のスケールを送る(frame callback もその出力が答える)。境目での行き来はヒステリシスが吸う。落としたときは、選んだ出力が変わっていなければ何も送らない(2026-10-07、S5 の後のユーザーの決定「動かしている間も切り替える」。それまでは移動の間は送らず、落としたときに決めた)。リサイズは configure と ack、min / max でクランプ(スケールは commit ごとに選び直す。前のまま)。**窓の surface が最後に enter する出力は窓の出力**: 窓の出力は他の出力の後に enter させ、後から別の出力に入ったか、窓の出力が先に入っていた出力に変わったときは、窓の出力を leave して enter し直す(mpv はいちばん新しく enter した出力の refresh を表示の速さにする。S6a の s6-media、15.10)。**移動は大きさの状態も変える**(2026-10-07、U4 の間のユーザーの求め「ウィンドウスナップがほしいです。ドラッグして画面の上に当てたら最大、最大化の状態でウィンドウをドラッグすると通常のウィンドウに」。それまでは最大化と fullscreen の窓の移動を断った。15.11): 移動(Mod+ドラッグ、SSD の帯、xdg の move)でポインタを出力の上の縁(使える領域の上の端から 10 論理 px 未満か、その上のパネルの上。その点の真上に別の出力がなく、押した所から 10 px 以上動いた後。WF の move の閾値)に当てる間、その出力の使える領域に半透明の単色の予告を窓の上、top の層の下に出し(当たらない)、そこで落とすとその出力で最大化する(窓の出力がほかの出力でも。`set_mode` の束で。戻る場所は移動の前の場所、最大化から出た窓なら最大化の前の場所、それもなければ最大化を出た所)。最大化した窓の移動は断らず、ポインタが押した所から 10 px 動くと覚えた大きさの normal を求め(同じ束)、クライアントがその大きさを取るか 100 ms が過ぎるまで窓を動かさず、それから置かれたときのポインタの下(最大化の枠でポインタがいた幅の割合と上からの距離。距離が新しい高さを越えるなら高さの割合)に置いて移動を続け、その後もクライアントが遅れて大きさを変えればポインタの下に置き直す(遅い ack でも跳ばない)。VT の切り替え(pause)とロックで終わった移動はスナップしない(ユーザーの落としではない)。fullscreen の窓の移動と最大化の窓のリサイズは断る。ポリシーに伝えるのは前のとおり始まりと終わりの 1 回(終わりの状態は Maximized か Normal)。
18. **popup は Smithay の `PopupManager` と `PopupGrab`**(3 の 3 の補い)。制約は親の出力の使える領域。
19. **workspace は契約に入れない**。C# が `SetVisible` で作る(決めること 6)。ext-workspace は M6。
20. **バックエンドへの行動は `BackendControl` を通す**(`switch_vt`、`configure_outputs(test | apply)`、`set_power`、`set_color`、`exit`。`TtyApp` と `NestedApp` が実装し、ネストは `Unsupported`)。filter は `Intercept(Action)` を返し、ループの側が実行する。IPC とポリシーの行動は `State` の列に積み、dispatch の後に流す。calloop の源(IPC、ポリシーのソケット、inotify、子の pidfd)は `Runtime` が登録し、`State` は純粋な部分(`Failover`、`Supervisor`、`Config`)を持つ。

**出力**
21. **複数出力の TTY**: 接続されている出力をプロファイルどおりにすべて駆動し、無効にした出力だけを消す(AllOff をやめる)。「駆動せず触らない」状態は M2 に作らない(s5-undriven はやめた)。VT の pause で模型を壊さず、activate(Smithay が全コネクタを外す)で `DesiredOutputs` を当て直す。
22. **複数出力の modeset の調停は自前**(X4 を決めた): 外す出力を消す → 点ける出力ごとに `DrmCompositor::new`(最初のバッファの ALLOW_MODESET の TEST_ONLY)→ 断られたら implicit の修飾子で 1 回やり直し、だめなら前の集合へ戻す。全体の TEST はしない(Smithay にない。drm-rs で組むのは M5 の大きさ)。
23. **出力の識別とプロファイル**: EDID の製造元、製品コード、シリアル、名前(シリアルが空ならコネクタ名)。`outputs.toml` が唯一の持続する置き場(モニタごと)。優先順は 実行中の変更 > `outputs.toml` > 自動。再読込は実行中の変更を上書きしない。最初の `outputs.toml` は kanshi の位置とモード、WF のスケールから作る。
24. **出力の設定の経路は 1 つ**: app が持つ `DesiredOutputs`(モード、位置、スケール、transform、色、電源)が唯一の源。`HdrDriver` は目標をそこから読み、activate、起床、hotplug で当て直す(ADR-008 決定 2 の形)。純粋な `plan` は `KmsSteps`(configurator。出力ごとの TEST と戻し)、`ColorSteps`(`ColorSwitch` の自分の TEST。ADR-008)、`Relayout`、`Power` に分ける。モードを変えた後で色が失敗したら、新しいモードの SDR のまま理由を返す。**DP-2 の HDR は 60 Hz を超えると規則で断る**(`hdr_max_refresh_hz`、設定で変えられる。i915 は bpc を下げて TEST を通しそうなので TEST には頼らない)。
25. **hotplug**: 純粋な `output::hotplug` の束ね(2.5 秒、5 秒の安定。DPMS で消している出力の切断は保留)に、app が(コネクタの事実、電源)を渡す。backend は事実を報告するだけ。強制の probe はしない(例外: mode を 1 つも挙げず、カーネルが切断と言わないコネクタだけは mode を読むために probe する。S6a までは drm-rs の読みが mode のないコネクタをいつも probe させ、読みのたびに約 0.7 秒ループを止めていた。15.10)。出力の global は 5 秒後に消す。全部消えたら置き場。事実が変わっても同じモニタ(EDID の識別、HDR のシンク、物理の大きさが同じ。大きさは両方の読みが述べるときだけ比べ、EDID の 0 は「述べない」。S6a の AV アンプは電源の入り切りのたびに 0x0 と 530x300 を交互に述べた。15.10)を見せる head は去りも来もせず、事実に合わせて構成し直すだけ(出力と global は残る。望むモードがもうないときだけ駆動し直す。別の VT のデスクトップの probe でモードの一覧が変わる。S5 の後、15.9)。5 秒の内に同じモニタで戻った切断(電源ボタンやアンプの入り切りの flap)は出力も窓も動かさない。ID の対応(`OutputId` ↔ `HeadId` ↔ `HeadIdentity`)は `app::outputs` の 1 つの表。L0 は `K: Copy + Ord` で受ける。
26. **DPMS**: `ApplyStep::Power` を `DesiredOutputs` に通す(activate と起床の後も消えたまま)。off は `DrmCompositor::clear()` と落ちたフレームの片付け。組み込みの idle の DPMS(`[power] dpms_timeout`、WF の 2700 秒と `disable_on_fullscreen`)と、試験とセッション用の `kokectl output … power`。入力で点けるかは設定(既定は点ける)。
27. **起床**: D-Bus を使わず、CLOCK_BOOTTIME − CLOCK_MONOTONIC の跳びで検出する。全出力を検査する(heads、link-status、CRTC の ACTIVE とモード、`reset_state` と全面、色の書き直し、到達可能)。**保留のフリップは捨てない**: 起床の後 N(= 3)refresh の間にフリップの事象が来なければ、`ScanoutChain::abandon_flip`(`frame_submitted`)で捨てる(i915 は眠る前に commit を終えることが多く、事象が遅れて来るだけのことがある)。眠りをまたいで保留のフリップの 1 秒の見張りは WARN でなく INFO「flip pending across a suspend for 1s」(この戻り道が扱う。15.10)。眠る前の lock は任意で swayidle の `before-sleep`。

**シェル、カーソル、装飾**
28. **layer-shell は Smithay の `LayerMap`**。丸めが ADR-012 と一致することを proptest で見る。
29. **カーソル**: xcursor crate でテーマを読み、(形, px) のキャッシュ、使わない px の追い出し。描画は `ImageElement`。`XCURSOR_THEME`(既定 `default`)と `XCURSOR_SIZE` を子に渡す。
30. **idle-notify は自前の ext-idle-notify-v1**。タイマは koke-timing の上で、試験は ManualClock。間引きは要らない(最後の活動の時刻を置くだけ)。
31. **SSD は Rust の組み込み**: 縁、帯、3 つのボタンを単色で、文字なし。`decor` は M6 の `ui` までのつなぎで、`Parts` とヒット領域から動作への写しが `ui` に残す契約。交渉は xdg-decoration と KDE で、クライアントの希望に従い、希望がなければ決めること 5。装飾の形は `ManageReply` のフィールド(別の命令にしない)。

**フレームと同期**
32. **koke-timing(L0)**: `VblankClock` と `HostFrameClock` をテストごと移し、1 つの `FrameClock` trait の実装にする。tracing は使わず診断の事象を返し、app がログに書く(4 つのログの試験は書き直す)。共有するのは代わりのタイマとバリアの規則、純粋な `callback_due(last, visible, refresh, now)`。surface ごとの主出力と見えるかは surface の `data_map` に置き(surface と一緒に消える)、app が `ScaleSelector` で計算する。surface が最後に enter する出力は、歩調をとるこの主出力(窓の出力)にする(3 の 17。クライアントは最後に enter した出力の refresh で歩調を見積もる。S6a、15.10)。
33. **drm-syncobj**: `supports_syncobj_eventfd` のときだけ global。acquire は `FenceBlocker` と同じ形の blocker。release は `in_flight`。M-FENCE-DEVICE を入れる。blocker に止められたまま surface と一緒に落ちた commit の release point も、落ちるときに signal する(Smithay の patch の 4 つ目。S6a、15.10)。
34. **dmabuf feedback**: §8 は M1a の既定の feedback で満たす。surface ごと、出力ごとの tranche は M5(直接スキャンアウトと一緒)。

**プロセスと特権**
35. **特権は `ClientCaps` のビット集合**(`input_method`、`virtual_keyboard`、`session_lock`、`data_control`)。IM と VK は kokeWM が起動した fcitx5 だけ(socketpair の `WAYLAND_SOCKET`。X3 で fcitx5 が接続を複数開くと分かれば、生きている子の SO_PEERCRED の pid で)。session-lock と data-control は普通のクライアントに出す(cliphist)。security-context は M3(Flatpak のアプリがない)。M3 への申し送り: shortcuts-inhibit の global は隠せないので、sandbox のクライアントの inhibitor は有効にしない。
36. **監督**: `Supervisor` が `RestartMode::{Eager, OnDemand, Never}` を持つ(fcitx5 と C# のホストは Eager、satellite は OnDemand、`[[startup]]` は `restart = "never" | "on-failure"`、既定は never)。0.5 / 1 / 2 / 4 秒、20 秒に 5 回で諦める。再起動は SIGTERM → プロセスの終わりと、そのクライアントの departure の両方を待つ → 起動。止めるのは記録した pid かプロセスグループだけ。起動した子は `started client pid=` の印をログに出す(`tty-run.sh` の後片付けが使う)。
37. **satellite と環境**: 起動時に X のソケットを作り、`DISPLAY` を子の環境に入れ、最初の接続で `xwayland-satellite :N -listenfd …`。ソケットは Smithay の `x11_sockets.rs`(MIT)を出典つきで移植し、次を変える: 抽象の名前を先に bind し EADDRINUSE ならその番号を飛ばす、ファイルのパスは `connect()` が断られたときだけ消す、Drop では自分が作ったものだけ消す。
   - 子の環境: `WAYLAND_DISPLAY`、`DISPLAY`、`XDG_CURRENT_DESKTOP=kokeWM`、`XCURSOR_*`、`XMODIFIERS=@im=fcitx`、`QT_IM_MODULES="wayland;fcitx"`。
   - systemd / D-Bus への import は `[session] import_environment`(既定は切、ネストでは断る)。入れたら終わりで元の環境に戻す。portal の見本 `kokeWM-portals.conf`(default=kde、wlr は M3 まで外す)を木に置き、入れるのはユーザー。

**設定、IPC、依存、記録**
38. **設定は TOML、IPC は Unix ソケットの JSON lines**(koke-ipc、`$XDG_RUNTIME_DIR/kokewm-<WAYLAND_DISPLAY>.sock`、同じ uid だけ。`XDG_RUNTIME_DIR` がなければ `/run/user/<uid>` に逃げずに失敗)。IPC の中身は文書にした JSON の値。起動時の不正な設定は組み込みの既定と WARN で動く。`--config-dir` で読む場所と `--save` の書く場所を 1 つに。`kokewm --check-config`。
39. **依存**: xcursor、toml、serde(kokewm-core)、prost(koke-policy)、serde / serde_json(koke-ipc)、prost-build(koke-policy の dev。生成物は木に入れ、試験が生成し直して比べ、`KOKE_REGEN=1` で書く。生成物は `#[allow(missing_docs)]` と clippy の許可)。rustix に `net`(socketpair、SO_PEERCRED、X のソケット)。zbus、smithay-drm-extras、notify は入れない。
40. **ログ**: キーの事象の keysym と keycode、IME の文字列、選択の中身、窓の題をどのレベルでも書かない(数と長さだけ)。U4 のログはコミットしない(census の数とユーザーのメモだけ)。
41. **やらないこと**: 直接スキャンアウト、カーソルプレーン、VRR、scanout の tranche、全体の TEST、駆動しない出力の状態、security-context、wtype の keymap、ネストの複数の窓、ホストの explicit sync と pointer lock、デバイスロストからの復帰、per-pass の GPU のタイムスタンプ、wlcs、8 時間のソーク(U4 の census の曲線で代える)、wlr-output-management / power(M6)、vkms(m1a-plan 5.6 の理由のまま)。

## 4. モジュールの設計

### 4.1 層と依存

| crate / 場所 | 層 | 責務(一文) | 依存 |
|---|---|---|---|
| `koke-timing` | L0 | 出力ごとのフレームの時計と、callback とバリアの時刻の規則を、純粋な状態機械で提供する | koke-time |
| `koke-policy` | 契約 | WM のポリシーの契約と、その検査、簿記、組み込みの `FloatingPolicy`、wire を提供する | koke-time、prost、thiserror |
| `koke-ipc` | 契約 | kokectl と kokeWM の間の要求と応答と行の区切りを提供する | serde、serde_json、thiserror |
| `kokewm-core` | L2 / L3 | 既存 + 4.2–4.11 | + 上の 3 つ、xcursor、toml、serde |
| `kokectl` | bin | 引数を読み、koke-ipc で要求を送り、結果を出す | koke-ipc、anyhow |
| `policy/`(C#) | 外 | SDK、ホスト、既定のポリシー、試験 | Google.Protobuf、xunit |

- ADR-007 に「契約」の区分を足す: workspace の依存は koke-time だけ(`session` の期限)、app の語彙は許す、内部の型は wire に出さない。`koke-policy` の中で `contract` は prost を見ない。
- `check-deps.sh`: `allowed` と、`external` に koke-timing、koke-policy、koke-ipc、kokectl の行を足す。
- エラーは thiserror(`PolicyError`、`WireError`、`IpcError`、`ConfigError`、`CursorError`、`ConfigureError`、`XwaylandError`、`SupervisorError`)。anyhow は `main.rs`、`kokectl`、app の最上位だけ。可視性は `pub(crate)`。L0 と契約の crate は `#![warn(missing_docs)]`。

### 4.2 input(kokewm-core の `input`。純粋)

```rust
pub(crate) enum InputEvent {
    Key { code: Keycode, pressed: bool, time_us: u64, source: KeySource },
    PointerMotion { delta: Point<f64, GlobalLogical>, unaccel: Point<f64, GlobalLogical>, time_us: u64 },
    PointerMotionAbsolute { output: OutputKey, at: Point<f64, OutputLogical>, time_us: u64 },
    PointerButton { button: u32, pressed: bool, time_us: u64 },
    PointerAxis(AxisFrame), Gesture(GestureEvent),
    KeyboardReset { held: Vec<Keycode> }, PointerLeft,     // ネストのホストの enter / leave など
    DeviceAdded(DeviceInfo), DeviceRemoved(DeviceId),
}
pub(crate) struct RouteContext { pub locked: bool, pub shortcuts_inhibited: bool, pub im_grab: bool }
pub(crate) enum KeyRoute { Client, InputMethod, Swallow, Action(Action) }
impl KeyRouter {
    pub(crate) fn emergency(&self, code: Keycode, mods: Mods) -> Option<EmergencyAction>; // 保留の前に
    pub(crate) fn route(&mut self, k: &KeyInput<'_>, cx: &RouteContext) -> KeyRoute;
    pub(crate) fn im_released(&mut self) -> Vec<Keycode>;   // IM の grab にだけ送る合成の release
    pub(crate) fn set_bindings(&mut self, table: BindingTable); // 作り直し
    pub(crate) fn repeat_due(&mut self, now: MonoTime) -> Option<Action>;
}
pub(crate) struct BindingSpec { /* trigger、mods、flags */ }
impl BindingSpec { pub(crate) fn parse(s: &str, m: ModKey) -> Result<Self, BindingError>; }
pub(crate) enum Tier { Emergency, Config, Policy }       // この順で勝つ
pub(crate) struct HoldQueue { /* 64 件。キーとボタンは順に、モーションはまとめる */ }
pub(crate) struct ConstraintGate { /* 有効化 → 相対の送出 → lock / confine のクランプ */ }
pub(crate) fn device_settings(dev: &DeviceInfo, cfg: &DeviceConfig) -> DeviceSettings;
```
- `app::input::handle(state, ev)`: 緊急の組 → (`Callback` の答え待ちなら)`HoldQueue` → `keyboard.input(.., filter)` で `route` を `FilterResult` に直す → `Intercept(Action)` はループの側が `BackendControl` と `app::actions` で実行する。ポインタは `ConstraintGate` → ヒットテスト → `pointer.motion` / `relative_motion` / grab。

### 4.3 wm と koke-policy

```rust
// koke-policy::contract(.proto と同じ形の DTO。prost も内部の型も持たない)
pub struct PolicyWindowId { pub index: u32, pub generation: u32 }
pub struct World { pub serial: u64, pub outputs: Vec<OutputInfo>, pub windows: Vec<WindowInfo>,
                   pub stack: Vec<PolicyWindowId>, pub window_focus: Option<PolicyWindowId>,
                   pub keyboard_owner_kind: OwnerKind, pub pointer: (f64, f64) }
// WindowInfo: … minimized、hidden_by_policy、home: Option<(HeadIdentity, Rect)>
pub enum Event { WindowMapped(..), WindowUnmapped(..), WindowChanged { info, reason }, GeometryTaken { .. },
                 FocusChanged(..), OutputsChanged(..), InteractiveStarted { id, kind }, ModifiersReleased,
                 Session(SessionEvent) }
pub struct Request { pub seq: u64, pub budget_ms: u32, pub kind: RequestKind }
pub enum RequestKind { Manage { id, hints }, Binding { callback: CallbackId }, Activate { id, token } }
pub enum Reply { Manage(ManageReply /* 位置、フォーカス、装飾の形 */), Commands(Vec<Command>), Allow(bool) }
pub enum Command { Place { id, rect }, Focus { id }, Raise { id }, Lower { id }, SetVisible { id, visible },
                   SetState { id, state }, Close { id }, CancelInteractive { id }, Spawn { argv },
                   SetBindings(Vec<BindingDecl>) }   // BindingDecl の動作は Command か Callback(id)
pub trait Policy { fn decide(&mut self, w: &World, r: &Request) -> Reply;
                   fn notify(&mut self, w: &World, e: &Event) -> Vec<Command>; }
pub struct FloatingPolicy { /* 規則と設定の値、巡回の一時の状態(引き継ぎで消す) */ }
pub mod check { pub fn command(c: Command, w: &World) -> Result<Checked, Rejected>; }
pub mod session { pub struct Arbiter { /* seq と期限だけ */ } }
pub mod wire { /* prost の生成物、varint の区切り、Decoder { max: 1 MiB } */ }
```
- `wm`(kokewm-core): `WindowRegistry`、`Stack`、`Focus`(ポリシーの窓のフォーカスと履歴)、`txn`、`world()`(領域のスナップショット)、`apply(WmOp)`、`verify_invariants()`、`rehome`。契約の型を知らない。`Stack` は家族(窓、そのダイアログ、その先のダイアログ)を一続きに、親をいちばん後ろに保つ(`Raise` は家族ごと前へ、`Lower` はダイアログを親のすぐ前で止める。C# の SDK の `Changes` も同じ規則。S6b の後、15.10)。
- `app::policy`: `bridge`(唯一の変換)、`Failover<P>`、`PolicyPort`(運ぶだけ。実装は `InProcess<P: Policy>`、`Remote`、`testkit::FakePolicy`)。
```rust
pub(crate) trait PolicyPort {
    fn request(&mut self, kind: RequestKind, world: &World, now: MonoTime) -> RequestId;
    fn notify(&mut self, ev: Event, world: &World);
    fn poll(&mut self, now: MonoTime, out: &mut Vec<Decision>);
    fn next_deadline(&self) -> Option<MonoTime>;
}
```
- pre-map: 最初の commit で `Manage` を求め、最初の configure は答えか期限まで遅らせる。`Remote` が 3 回続けて期限を過ぎたら `Failover` は `Unresponsive` にし、再接続まで FloatingPolicy に答えさせる。

### 4.4 出力

```rust
// app::outputs(State.output / output_frame を置き換える。ID の対応の唯一の表)
pub(crate) struct Outputs { /* OutputId → { output, frame, head: HeadId, identity: HeadIdentity, usable } */ }
pub(crate) struct DesiredOutputs { /* HeadId → { enabled, mode, position, scale, transform, color, power } */ }
// koke-geom
impl Scale120 { pub fn from_f64_rounded(v: f64) -> Result<Self, ScaleError>; }
pub struct ScaleSelector<K: Copy + Ord> { /* 相手の面積が 1.5 倍を超えたら切り替える */ }
pub fn repack(outputs: &[OutputPlacement]) -> Vec<Rect<i32, GlobalLogical>>;
// output::configure(純粋。KMS を知らない)
pub(crate) struct Plan { pub kms: Vec<KmsStep>, pub color: Vec<ColorStep>, pub relayout: bool, pub power: Vec<PowerStep> }
pub(crate) fn plan(current: &DesiredOutputs, desired: &DesiredOutputs, rules: &Rules) -> Result<Plan, PlanError>;
pub(crate) trait OutputConfigurator {
    fn heads(&self) -> &[Head];
    fn test(&self, kms: &[KmsStep]) -> Result<(), ConfigureError>;   // 静的な検査(モード、CRTC)。KMS に触れない
    fn apply(&mut self, kms: &[KmsStep]) -> Result<(), ConfigureError>; // 消す → 出力ごとに作る → 失敗で前の集合へ
}
// app::profiles(純粋)
pub(crate) fn resolve(heads: &[Head], saved: &Profiles, runtime: &Overrides) -> DesiredOutputs;
// output::hotplug(純粋。app が事実と電源を渡す)
pub(crate) struct Debouncer<K: Copy + Ord> { /* 2.5 s、5 s、電源を切った出力の切断を保留 */ }
// app::wake
pub(crate) struct WakeDetector { /* BOOTTIME − MONOTONIC の前の値 */ }
// output::drm::kms
trait ScanoutChain { …; fn abandon_flip(&mut self); }   // frame_submitted。起床の後 N refresh で
```
- スケールの変化でやること(設計書 §6.8): fractional scale と `preferred_buffer_scale` の送り直し、`repack`、窓のクランプ、キャッシュの削減、layer の再 configure、`invalidate_render_state(ScaleChanged)`。
- census: `app.outputs`、`app.output_globals`。出力の集合が変わる試験は、同じ集合に戻してから比べる。

### 4.5 koke-timing

```rust
pub trait FrameClock { fn handle(&mut self, ev: ClockEvent, now: MonoTime) -> ClockActions; }
pub struct VblankClock { .. }     // 保留のフリップは 1 つ、答えないフリップの callback は 1 refresh 後、見張り
pub struct HostFrameClock { .. }
pub struct FallbackTimer { .. }   // 消えた出力、pause、主出力のない surface の約 1 Hz とバリア
pub fn callback_due(last: MonoTime, visible: bool, refresh: Duration, now: MonoTime) -> Option<MonoTime>;
pub enum Diagnostic { .. }        // app が tracing で書く
```
- テストを先に移して赤を見てから移す。2 出力に載る surface の callback が両方の速さの和になる問題(m1a-plan:4455)は、主出力だけで数えて閉じる(B1)。
- fifo / commit-timing のバリアは主出力の再描画の後、主出力がなければ代わりのタイマで signal。どの blocker の源も `blocker_cleared` を呼ぶ。

### 4.6 シェルとプロトコル(app)

- `app::globals` に関心ごとのまとまりを作る(`shell`、`selection`、`session`、`pointer`、`activation`、`scale`、`present`)。トップの `protocols` は自前の実装(IME のシェル、VK、idle-notify)だけ。
- `decor`(純粋): `DecorationLayout::compute(geometry, focused, theme) -> Parts`(縁、帯、ボタン、ヒット領域)。縁は最低 1 物理 px。
- `cursor`: `CursorImages` trait(実装は xcursor、試験は偽物)、`CursorCache`(`get`、`retain_sizes`)。
- `app::lock`: `LockState { Unlocked, Locking { waiting }, Locked, Abandoned }`。`waiting` は点いていて session が有効な出力だけ。消えている出力は覆ったとみなし、点けた後の最初のフレームの前に cover を出す。
- `app::idle`: 自前の ext-idle-notify-v1(3 の 30)と idle-inhibit(点いた出力に見えている surface の inhibitor だけ)。DPMS の時間も同じ活動の時刻から。
- `app::activation`: 30 秒の期限、map まで遅らせ、ポリシーの `Activate`、lock 中は解除まで。
- `app::focus`: `FocusTarget { Window, Popup, Layer, Lock, ImePopup }`、`effective`、3 の 16 のヒットテスト。
- `elements::scene`: layer の 4 層、lock、IME の popup、装飾、popup、DnD のアイコン、出力ごとのカーソル。

### 4.7 プロセス

```rust
pub(crate) enum RestartMode { Eager, OnDemand, Never }
pub(crate) struct Supervisor { /* services: Satellite、InputMethod、PolicyHost、Startup(n) */ }
impl Supervisor {
    pub(crate) fn exited(&mut self, svc: ServiceId, how: ExitKind, now: MonoTime) -> SupervisorAction;
    pub(crate) fn departed(&mut self, svc: ServiceId, now: MonoTime) -> SupervisorAction; // クライアントが去った
    pub(crate) fn restart_requested(&mut self, svc: ServiceId, now: MonoTime) -> SupervisorAction;
}
pub(crate) trait XwaylandBridge { fn display(&self) -> &str; fn listen_fds(&self) -> Vec<BorrowedFd<'_>>;
    fn connection_pending(&mut self) -> Result<SpawnRequest, XwaylandError>; fn exited(&mut self); }
```
- `app::spawn`: `ClientLauncher` を広げる(socketpair と `ClientCaps`、fd の受け渡し、3 の 37 の環境)。
- `app::xwayland::X11Sockets`: 3 の 37 の移植。試験は表示番号の範囲を外から渡す。
- `app::policy::Remote`: calloop の fd、handshake の `protocol_version`、1 秒の ping、出す側の上限(読まない相手は切る)。

### 4.8 IME

- 純粋な `ime::Relay`(`handle(RelayEvent) -> RelayActions`)と `place_ime_popup`。自前のシェル `protocols::text_input_v3`、`protocols::input_method_v2`、`protocols::virtual_keyboard`。
- **`app::ime` がつなぎ**(設計書の「protocols のモジュールは互いを参照しない」を守る)。im-v2 のシェルが grab の資源を持ち、keymap、modifiers、repeat_info を送る。app は xkb とリピートの変化をシェルに知らせる。`RouteContext.im_grab` = シェルに生きた grab があり Relay が有効。
- 片付けは資源の `destroyed` で行う(VK の `release_source`、Relay の `im_gone`、grab への合成の release)。`ClientData::disconnected` は `&self` だけなので departure の pipe だけを使う。
- fcitx5: `Supervisor`(Eager)が特権で起動。`DISPLAY` の用意の後。再起動は 3 の 36 の順で、新しい IM は古い接続が去ってから受ける。本物のバスでは起動の前に `busctl --user status org.fcitx.Fcitx5` で持ち主を見て、他の pid が持っていれば起動せず理由を出す。`-r` は渡さない。

### 4.9 設定と IPC

```rust
pub(crate) struct Config { pub input, pub bindings, pub startup, pub cursor, pub decoration, pub xwayland,
    pub ime, pub policy, pub selection, pub power /* dpms_timeout、disable_on_fullscreen */, pub session }
pub(crate) fn parse(text: &str) -> Result<Config, ConfigError>;   // 未知のキーと範囲を全部検証
pub(crate) struct ConfigWatcher { /* rustix の inotify、symlink の先、50 ms の debounce */ }
// koke-ipc
pub enum Request { Outputs, OutputScale { .. }, OutputHdr { .. }, OutputPower { .. },
                   ImeRestart, PolicyRestart, ConfigReload, DebugCensus, Version }
pub enum Response { Ok(serde_json::Value), Error { code: ErrorCode, message: String } }
pub struct LineCodec { max: usize }   // 1 MiB
```
- kokectl: `outputs`、`output <name> scale <s> [--save]`、`output <name> hdr on|off [--sdr-white N] [--save]`、`output <name|*> power on|off`、`ime restart`、`policy restart`、`config reload`、`debug census`、`version`。終了コード 0 / 1 断られた / 2 使い方 / 3 つながらない。

### 4.10 backend

- `backend::tty::input`: libinput と udev の seat。事象の変換は純粋な関数。pause で `suspend()`、activate で `resume()`。DeviceAdded で設定と LED を当て直す。
- `backend::tty::udev`: drm の change を事実として app へ(束ねは `output::hotplug`)。
- `backend::tty::heads`: 接続の走査(強制の probe なし)、EDID の識別、モードの一覧、link-status。
- `backend::nested::host_input`: ホストの `wl_seat` は v8 があれば v8(`axis_value120`)、なければ `axis_discrete`。`wl_keyboard` の keymap は捨てる。kokeWM の窓に `zwp_keyboard_shortcuts_inhibitor_v1` を求める。ホストのカーソルは隠す。

### 4.11 testkit と e2e

- `Fixture::with_outputs(&[OutputSpec])`(段階 1 の A0。既定は 1.5 と 1.0)、`inject`、`key_combo`、`pointer_at`、`click`、`drag`、`advance`(ManualClock)。
- `Sandbox`: HOME と XDG の全ディレクトリ(CONFIG、DATA、CACHE、STATE、RUNTIME)を `target/<test>/` に、専用のバス。`DBUS_SESSION_BUS_ADDRESS` が Sandbox の中を指さなければ fcitx5 を起動しない。
- `testkit::host_input`: ハーネスの runtime の中の絶対パスのソケットにだけつなぎ、仮想の装置を作る前に SO_PEERCRED の pid が起動した sway の pid と同じかを見る(違えば panic)。
- 偽物: `FakePolicy`、`FakeKms`(N コネクタ、hotplug、link-status、`clear`、遅れて来るフリップと来ないフリップ)、`FakeUdev`、起床の偽物、偽の satellite、偽の IM。

## 5. 作業の分け方

規則は M1a / M1b と同じ: テストを先に書き赤を見る。ビルドとテストは `flock target/locks/build.lock` の下で `scripts/capped.sh`(dotnet も)。作業者ごとに worktree と `CARGO_TARGET_DIR`。`/tmp` に書かない(X のソケットだけ例外)。変異は写しでだけ。`WAYLAND_DISPLAY`、`WAYLAND_SOCKET`、`DISPLAY`、`DBUS_SESSION_BUS_ADDRESS` を外し、試験は `Sandbox` を使う。
- エージェントは VT、DRM マスター、logind、suspend、ユーザーのデスクトップの Wayfire と fcitx5 に触らない。uinput、evdev への書き込み、ydotool、evemu、wtype、xdotool / XTest を試験、スパイク、スクリプトで使わない(`check.sh` が grep で落とす)。X1 と X3 は e2e のハーネスの中だけ。`check-gpu.sh` とスパイクの前後に `desktop-fingerprint.sh`。
- プロセスは記録した pid かプロセスグループでだけ止める(名前で `pkill` しない)。
- **S5a / S5 / S6 の間は** `/dev/dri/card*` を開くもの、VK_KHR_display、GPU テスト、e2e、dotnet のビルドを回さない。**U4 の間**も GPU テストと e2e を回さず、ビルドは `capped.sh` に低いメモリの上限と `OOMScoreAdjust=1000` で(OOM で kokeWM が選ばれないように。無ければ足す)。kokectl は読むだけの命令を、頼まれたときだけ。U4 の kokeWM を止めるのはチャットで確かめてから。
- kokewm-core を同時に触る作業者は 2–3 まで(ビルドのロックと app/mod.rs、seat.rs、scene.rs、Fixture の衝突)。`app::globals` と `Outputs` の継ぎ目を先に入れる。

**チェックポイント**: 段階ごとに CP-M2-n(レビュー班 3 観点 + 反証役 1、`check.sh`、`check-gpu.sh`、`check-cs.sh`、docs、`m2` へのコミット。直前に gpg-agent をユーザーに準備してもらう)。2026-10-05 20:37 の後は Codex にも出し、main へのマージの前に Claude だけで見た CP を Codex で見直す。

### 段階 0: 準備とスパイク(0.75–1 週)

- P0: M1b の段階 5 をコミットし、ブランチ `m2` を作る。ユーザーの決定(12 章)。
- P1(M1a / M1b の完了の文書と ADR のステータス): ユーザーの指示どおり後に回したまま。M2 の追記は追記として書き、ステータスは変えない。
- P2 継ぎ目(段階 1–2 の分だけ。型検査だけ): `InputEvent`、`KeyRouter::route`、`BindingSpec`、`HoldQueue`、`FocusTarget` と `effective`、`Hit`、`Outputs`、`DesiredOutputs`、`Plan`、`OutputConfigurator`、`SceneSnapshot` の層と順の関数、`PolicyPort`、`Failover`、`WmOp`、契約の DTO と `.proto`、`BackendControl`、`app::globals`。後の段階の継ぎ目(`ClientCaps`、`Supervisor`、`XwaylandBridge`、`CursorImages`、IME のシェル)は各段階の始めに書く。
- P3: ADR-007 の追記(契約の区分)、`check-deps.sh` の `allowed` と `external`、Smithay の features、rustix の `net`、prost-build(dev)。
- P4: M0 からの持ち越し: census の並行の試験を決定的にする。
- P5 安全の道具: `Sandbox`、`host_input` の守り、`check.sh` の禁止の grep、`scripts/desktop-fingerprint.sh`(読むだけ: `org.fcitx.Fcitx5` の持ち主の pid、systemd のユーザーの環境、`/tmp/.X11-unix` と `/run/user/1000` の listen、fcitx5 / Xwayland / satellite の pid、`~/.config/kokewm` の有無)。

| ID | スパイク | 結果 |
|---|---|---|
| X1 | headless sway の仮想の装置: `zwlr_virtual_pointer_v1` と `zwp_virtual_keyboard_v1` で seat に capability が出て、ネストの kokeWM の窓に enter とキーが届くか。keymap と keycode の関係 | e2e の入力の注入の方式(A10) |
| X2 | C# の wire: net10.0 と xunit、`protoc --csharp_out`、Google.Protobuf、varint の区切りで prost と往復、Unix ソケットで 1 万回の p50 / p99、起動から handshake まで | `target/m2-x2/`。止める点。期限の値 |
| X3 | **im-v2 の煙**(kokeWM なし): headless sway 1.12 の中で、Sandbox の fcitx5 5.1.22 + fcitx5-skk(既定の規則、`SKK-JISYO.L`)に X1 の VK でキーを入れ、foot が確定するか。`WAYLAND_DEBUG` で記録: grab の keymap / repeat_info / modifiers、VK を作る頻度と keymap、接続の数、押しっぱなし、XIM の最初の接続、押したままのキーを VK で返す形 | 3 の 4 と 3 の 35 の確かめ。止める点 |

**依存**: P2 → 段階 1。P3 → 新しい crate。P5 → X1、X3、A10、すべての e2e。X1 → A10。X2 → W1、W3。X3 → I3、I4(I1 は待たない)。

### 段階 1: 操作の芯(ネストで使える。3.25–4.25 週)

| ID | 内容 | 主なテスト |
|---|---|---|
| A0 | `Outputs` の表(`State.output` を置き換える)、2 出力の `Fixture`、出力ごとの enter / leave。ネストは 1 出力のまま | L2(2 出力): 境目の窓に enter が 2 つ、離れると leave |
| A1 | `input` の純粋部: `InputEvent`、緊急の組(保留の前)、`BindingSpec::parse`、層と優先、照合とフラグ、リピート、段 1–2 の台帳 | 表: 飲んだ press の release は飲む、緊急の組はいつも効く、jp の `Super+Shift+2` は raw で合う、IME のキーは結ばない、ぶつかるポリシーの宣言は断る、リピートは別のキーで止まる |
| A2 | seat と `app::input`: キーボード(最初に足す、keymap の代わり)、ポインタ、`Hit`、click-to-focus と前面、activated、`focus::effective`、選択と data device | L2: フォーカスと前面、enter / leave の順、keymap は 1 回、不正な keymap で既定、選択が渡る、census |
| A3 | 契約の DTO と `.proto`、`check`、`FloatingPolicy`(巡回の一時の状態)、`wm`(`Stack`、`Focus`、隠す / 最小化、`home`、`WmOp`、`world()`、不変条件)、`app::policy::bridge`、`Failover<InProcess>`。`Cascade` を置き換える | proptest(操作の列): フォーカスはマップ済みか無し、重なりは置換、どの窓も到達可能(見えるか巡回で出せる)、死んだ ID なし。bridge の往復。FloatingPolicy の表(配置、Alt+Tab の巡回、隠した窓も出す)。check の表 |
| A4 | 移動とリサイズ(すぐ始め、ポリシーへは通知)、`wm::txn`、xdg の move / resize、Mod+ドラッグ、min / max、最大化、最小化、fullscreen | L2: ドラッグ、ack の順、クランプ、最大化で位置と大きさが同じフレームで変わる、100 ms で当てる、`CancelInteractive` |
| A5 | popup: `PopupManager`、configure、grab(`set_focus` → `set_grab`、`popup_done` で外してフォーカスを戻す)、制約、reposition、入れ子 | L2: grab 中のキーは popup へ、外のクリックで `popup_done`、閉じた後のフォーカス、census |
| A6 | カーソル: xcursor、`CursorCache`、cursor-shape v2、surface と hotspot と offset、出力ごとの hotspot | L0: churn でも使う px だけ、`alt_names`。L2: shape、hotspot。L3: 1.5 で 36 px が 1:1 |
| A7 | SSD: 交渉(xdg、KDE。希望なしは決めること 5)、`decor`、帯で移動、縁でリサイズ、ボタン、`ManageReply` の装飾 | L0: 縁は 1 物理 px 以上。L2: 交渉の表、`Hit::Decoration`。L3: 装飾の画素 |
| A8 | 設定 v0: parse と検証、`ConfigWatcher`、最後の良い設定、起動時は既定と WARN、バインドの表の作り直し、`[[startup]]`、xkb とリピート、`mod = "auto"`、`--config-dir`、`--check-config` | 表: 不正な設定は前のまま、100 回の再読込、rename と symlink、debounce |
| A9 | ネストの入力の転送: v8 か `axis_discrete`、`KeyboardReset`、ホストへの shortcuts-inhibit、Mod は Super(効かなければ Alt と拒否リスト) | fake_wl_host: enter の keys、leave で release、v120 と discrete、inhibitor の有無で Mod |
| A10 | testkit の入力、`TestClient` の pointer / keyboard / popup / decoration、`testkit::host_input` | e2e: foot に打つ、クリック、Mod+ドラッグ、SSD の帯、メニュー、Mod+Shift+E を 2 回で終了 |
| A11 | DnD | L2: 2 つのクライアントの間、取り消し、census |
| A12 | CLI: `--config-dir`、`--check-config`、デバッグの旗の整理の一覧(O8 で実行) | CLI の表 |
| A13 | 1 出力の fractional-scale、viewporter、wl_compositor v6、`send_surface_state`、`follow_host` で送り直し | L2: 最初の configure の前に preferred の scale、1.5 で 180 / 120 と 2。L3: viewport の小数の src |
| F1a | koke-timing(3 の 32): `FrameClock`、2 つの時計をテストごと移す、診断の事象、`FallbackTimer`、`callback_due`(並行。P3 だけに依存) | 移した試験が全部通る、代わりのタイマ、見えない surface の約 1 Hz |

**依存**: A0 → A2、B1。A1 → A2 → A4、A5、A7、A10。A3 → A4(`wm` と `txn`)、D6。A9 + X1 + P5 → A10。A6、A8、A11、A13 は A2 の後。F1a は独立。

**CP-M2-1**(観点: 入力とフォーカスの正しさ / プロトコルの守り / 契約の形が C# に耐えるか)。任意の U3。

### 段階 2: TTY と複数出力(2.5–3 週)

| ID | 内容 | 主なテスト |
|---|---|---|
| B1 | 複数出力の描画: 出力ごとの redraw と frame callback(`data_map` の主出力と `callback_due`)、fullscreen と最大化は窓の出力、出力の追加と削除の道 | L2: callback は主出力の速さだけ、消すと窓が残りの出力へ |
| B2 | koke-geom: `ScaleSelector`、`from_f64_rounded`、`repack` | proptest: 振動しない、`repack` の後に `validate_layout`、冪等 |
| B3 | 出力をまたぐスケール: `ScaleSelector`、popup はルート、layer は自分の出力、カーソルと DnD は最大 | L2: 境目で落とすと変わる |
| O1 | `DesiredOutputs`、`plan`(4 つに分ける)、`OutputConfigurator` と `app::tty::outputs`(3 の 22) | L0: plan の表。L2(FakeKms): 3 つ目で断られると前の集合へ、implicit で 1 回、スケールだけは KMS に触れない |
| O2a | `outputs.toml` の読み、EDID の識別(sysfs の 3 枚の EDID を、シリアルを伏せて試験に)、実行中の変更なしの `resolve`、最初の `outputs.toml` | L0: 優先、シリアルが空の 2 枚 |
| B4 | TTY の N 出力: 出力ごとの組(`OutputRenderState`、`DrmPresenter`、`FrameClock`、`HdrDriver`)、heads、起動の modeset の順、activate で `DesiredOutputs` を当て直す、出力ごとの stats と census | FakeKms(3 コネクタ): 無効の出力だけ消す、1 出力の HDR、pause / activate で模型が残る |
| B5 | libinput と入力の udev、VT のバインド、終了のバインド(2 回押し、lock 中は効かない)、activate の release を `KeyboardHandle::input` で、`DeviceConfig`、`--exit-after` を任意に | 純粋: 変換の表。L2: pause の間の release、activate の後に押しっぱなしなし |
| B6 | L3: 2 つの FakeScanout(1.0–2.0。transform 90 は最後)、3840 幅のバッファが 1:1 | ゴールデン |
| B7 | `tty-run.sh` の S5a / S5 のシナリオ、`tty_report` の複数出力、`--tty-check` で出力と EDID の識別を出す、前の検査(本物のプロファイルで動いているアプリ、VR)、実行ごとと終わりの入力の flush、セッションで 1 つの `--config-dir` | `--dry-run` の argv が CLI を通る |

**依存**: A0 + F1a → B1 → B3、B4。B2 → B3。A13 → B3。O1 → O2a → B4。A2 → B5。B1 + B4 → B6、B7。

**CP-M2-2**(観点: KMS と複数出力の安全 / 丸めと隙間 / 入力とセッション)→ **S5a**。

### 段階 3: 日常のプロトコルと周辺プロセス(2.5–3 週)

| ID | 内容 | 主なテスト |
|---|---|---|
| D1 | layer-shell | proptest: 丸め。L2: 排他領域、exclusive のフォーカス、出力の削除 |
| D2 | primary-selection(既定は off)、wlr と ext の data-control | L2: 終わった後の選択、data-control。e2e: wl-copy → 終了 → cliphist → wl-paste |
| D3 | session-lock と 3 の 7 の規則 | L2: 点いた出力が描いてから `locked`、消えた出力は覆う扱い、cover、ロック中の FakePolicy の `Focus`、ロック中に開いた窓に enter なし、死んで cover のまま、VT の往復 |
| D4 | 自前の ext-idle-notify-v1、idle-inhibit | L2(ManualClock): 期限、見えない inhibitor は数えない、DPMS の後 |
| D5 | shortcuts-inhibit(段 3 と逃げのバインド)、pointer-constraints / relative / gestures(`ConstraintGate`) | L2: 最初のモーションから lock、confine、クランプ中も相対。e2e: マウスルック |
| D6 | xdg-activation(lock 中は遅らせる)、xdg-foreign v2 | L2: 期限、map の後、foreign の親 |
| D7 | `ClientCaps`、`Supervisor`(3 の 36)、socketpair の起動、`[[startup]]` の `restart` | L0: 再起動の規則。L2: global の表、再起動の順(早い再接続でも壊れない)。起動と刈り取り |
| D8 | satellite と X のソケット(3 の 37) | 偽の satellite: 最初の接続で起動、待ち直し、上限。L1: ロックのない生きた listener を飛ばして触らない。e2e: xterm、xdpyinfo |
| D9 | 子の環境、設定で入れる import(trait。既定は切、ネストは断る、終わりで戻す)、`kokeWM-portals.conf` の見本 | 切とネストで importer が呼ばれない、子の環境の表 |
| D10 | IPC の骨: koke-ipc、kokectl(`version`、`debug census`、`config reload`、`outputs`) | L0: 区切り、上限、ごみ。L2: 他の uid を断る、runtime のディレクトリがなければ失敗 |

**依存**: D7 → D2、D8、W2、I5。B1 → D1。A1 → D5。A3 → D6。A13 → D8。

**CP-M2-3**(観点: セキュリティ(特権、lock、data-control、X のソケット)/ 監督 / プロトコルの守り)→ **G-S5** → **S5**。

### 列 F: フレームと同期(B1 の後から並行。0.75–1.25 週)

| ID | 内容 | 主なテスト |
|---|---|---|
| F2 | presentation-time(TTY はフリップの時刻と seq、ネストはホストの presentation、落ちたフレームは discarded) | L2: 順と時刻、DPMS で落ちたフレーム |
| F3 | fifo と commit-timing(4.5) | L2: 出力を消しても FIFO が進む、複数の blocker、主出力のない surface |
| F4 | drm-syncobj、M-FENCE-DEVICE、`GpuError::Sync` と `HostError::UnknownBuffer` | L1: acquire の blocker、implicit を飛ばす、release は GPU の後。L3: 別の装置の fence |
| F6 | 測る: DP-2 の shm の写し、ネストのリサイズの嵐。結果で shm の送り先の再利用と staging への写し(M1a の持ち越し)を入れるか決める(予備から) | `#[ignore]` の計測 |

**依存**: B1 → F2、F3。F4 は段階 1 の後ならいつでも。**CP-M2-4**(観点: 同期と歩調 / 資源の寿命)。

### 段階 5: 出力の実行中の変更と復帰(1.5–2 週)

| ID | 内容 | 主なテスト |
|---|---|---|
| O2b | 実行中の変更、`--save`(`--config-dir` へ)、再読込は実行中の変更を上書きしない、スケールの変化でやること | L2: churn 1000 回で隙間なし・到達可能。L3: churn 100 回の台帳 |
| O3 | kokectl の `output … scale / hdr / power`、`ime restart`、`policy restart` | L2: 各要求。argv の表 |
| O4 | hotplug: `output::hotplug`、`diff`、追加と削除、Rust のクランプと `home`、ポリシーが戻す、global を遅れて消す、置き場、`PresentError::Host` の GPU point | L2(FakeUdev + FakeKms): 揺れは何も動かさない、抜去で移り戻ると元の位置、100 回で台帳 |
| O5 | DPMS(`Power` の段、組み込みの時間、`disable_on_fullscreen`、activate と起床の後も消えたまま、retire、代わりのタイマ、`PowerOn`) | L2: off の間の callback と FIFO、VT の往復の後も消えたまま、切断の保留。L3: 100 回で台帳 |
| O6 | 起床(3 の 27)、`abandon_flip`、`Woke` | L2: フリップが遅れて来る / 来ない、見張りが終了しない、link-status BAD、0x0 のやり直し、100 回 |
| O7 | 復帰の試験の枠: 各 100 回、census のキー、resume の遅延の stats | 枠そのもの |
| O8 | HDR を kokectl から(`DesiredOutputs` の色、`--save`、60 Hz を超える DP-2 は規則で断る)。デバッグの旗の整理 | L2: 保存して起動し直すと HDR、144 Hz は理由つきで断る、色の失敗で新しいモードの SDR |

**依存**: O1 → O2b、O8。F1a → O5、O6。D10 → O3。D4 → O5。D7 → O3 の `ime restart`(中身は I5)。

**CP-M2-5**(観点: 出力の構成と復帰の安全 / IPC と設定 / 資源の寿命)→ G-S6a → **S6a**(列 F の後)。

### 段階 6: C# のポリシー(段階 1 の後から並行。2–3 週)

| ID | 内容 | 主なテスト |
|---|---|---|
| W1 | `session::Arbiter`(seq と期限)、`wire`(`.proto` は A3、生成物と再生成の試験)、varint の区切り | L0(ManualClock): 期限、遅れた答えは捨てて数える、3 回で Unresponsive、全状態、2 つ目の接続を断る。wire: 分割の読み、上限、ごみ |
| W2 | `Remote`、`Failover` の結線、pre-map の待ち、`Callback` の `HoldQueue`、`txn`、Supervisor | L2(FakePolicy): 期限の後の答えで動かない、保留した Shift+a が新しいフォーカスで "A"、release は落ちない、遅い読み手を切る、戻ると全状態、切り替えで画面が動かない、workspace 2 で C# を kill しても全窓に届く |
| W3 | C# の solution `policy/`(Wire、Sdk、Host、Default、Tests)、`scripts/check-cs.sh` | xunit: 区切り、handshake、ping |
| W4 | SDK(窓の規則、配置、フォーカス、バインドの宣言)。メソッドチェーンを主に | xunit: 規則、差分が最小、宣言から `SetBindings` |
| W5 | 契約の適合試験を両方の実装に: どの命令も `check` を通る、期限、ID、全状態の再送。同じ命令を求めるのは新しい窓の配置の数本だけ(workspace は切) | 転写 |
| W6 | workspace(決めること 6) | 転写と e2e |
| W7 | e2e: 本物の C# のホスト。セッション用には `target/tty-subject/policy/` に publish | e2e |

**依存**: X2 → W1、W3。A3 → W1、W2。D7 → W2。W1 + W3 → W4 → W5、W6 → W7。I2–I5 と W4–W7 がぶつかれば IME を先に。

**CP-M2-6**(観点: 契約と期限 / 切り替えの見た目 / SDK の使い勝手)。

### 段階 7: IME(I1 は波 2 から。2.5–3.5 週)

| ID | 内容 | 主なテスト |
|---|---|---|
| I1 | `ime::Relay` と `place_ime_popup` | 表: 2 つ目の IM は unavailable、古い serial、切断で空の preedit、変化なしで done なし、Chromium の順、4000 バイト。配置の proptest |
| I2 | text-input-v3 のシェル(layer の surface にも) | L2: 往復、フォーカスの変化、layer の launcher へ、surrounding text |
| I3 | input-method-v2 のシェル、KeyRouter の段 4、`app::ime` | L2: grab の開始で keymap / modifiers / repeat_info が 1 回ずつ、変化で再送、grab の終わりと IM の死で合成の release、IME 中に開いたメニューに矢印と Enter が届き閉じると IM へ戻る、lock の時に grab があっても IM にキーが届かない |
| I4 | 自前の VK(3 の 4)と判定試験 (a)(b)(c)(2.1 の閾値) | 物理で押したままのキーを IM が VK で返すと、クライアントに press と release が 1 つずつ。偽の IM と、e2e で本物の fcitx5 |
| I5 | fcitx5 の監督: 特権の起動、環境、再起動の順、持ち主の検査、落ちた場合 | L2: 再起動で enter が送り直される、早い再接続でも壊れない |
| I6 | IME の popup の層、出力ごとのスケール。`get_input_popup_surface` で enter とスケールを送る(input popup に configure はない) | L2 / L3: 1.5 と 1.0 で候補の窓 |
| I7 | e2e(Sandbox の fcitx5-skk): `Nihongo` + space + Enter → `日本語`、IME 中のメニュー、`kokectl ime restart` の後、1 万回の台帳、打った印の文字列が trace のログに出ない | e2e |
| I8 | 押しっぱなし: fcitx5 #1699、umbriel #237 | L2 と e2e |

**依存**: A1 → I3。A5 → I3。D3 → I3。D1 → I2。X3 → I3、I4。D7 + D8 → I5。B3 → I6。I1–I5 → I6、I7、I8。

**CP-M2-7**(観点: IME の中継とキーの所有 / 押しっぱなしと再起動 / 特権)→ 任意の U3b → G-S6b → **S6b**。

### 段階 8: 受け入れ

- S6a と S6b は別々の関門(IME の遅れで復帰の試験を止めない)→ U4(7 章)。
- 解析(解析役 1 + 検算役 1、tty_report の上で)、2.1 の記録、ADR と文書(10 章)、M2 の完了の記録。main へのマージはユーザーに聞く(Codex の見直しの後)。

### 流れ(波)

| 波 | 中身 |
|---|---|
| 1 | 段階 0(P0、P2–P5、X1–X3) |
| 2 | 段階 1(A0、A1 を先に。F1a は並行)、W1 の wire と W3 の骨、I1 |
| 3 | 段階 2、W1 の残り → CP-M2-2 → S5a |
| 4 | 段階 3、列 F(B1 の後)、W2–W4、I2–I4 → CP-M2-3 → S5 |
| 5 | 段階 5、I5–I8、W5–W7 → CP-M2-5 → S6a。CP-M2-6 / 7 → S6b → U4 → 段階 8 |

- C# が遅れたら U4 は FloatingPolicy で始めてよい(s6-policy は別に記録)。

## 6. テスト

### 6.1 層

- L0(`check.sh`): koke-timing、koke-policy(contract、check、session、FloatingPolicy、wire)、koke-ipc、koke-geom、`input`、`decor`、`CursorCache`、`ime::Relay` と配置、`Supervisor`、`output::hotplug`、`plan`、`resolve`、`LockState`、`WakeDetector`、`wm::txn`、`bridge`、`Failover`、設定の parse。
- L1 / L2(`check.sh`): Fixture(2 出力、注入)、TestClient、偽物の一式。wm の `verify_invariants` を毎回の操作の後に。
- L3(`check-gpu.sh`): 2 つの FakeScanout の隙間、カーソル、装飾、DPMS と churn の台帳、drm-syncobj の装置の fence。
- e2e(`check-gpu.sh`、headless sway、Sandbox): ホストの入力の注入、C# のホスト、fcitx5-skk、cliphist、satellite。
- C#(`check-cs.sh`)。実機: S5a、S5、S6、U4 だけ。

### 6.2 ユーザーの機械なしに確かめられること

| 完了条件 | 自動 | 実機に残ること |
|---|---|---|
| 1 日本語入力 | 表、偽の IM、e2e の fcitx5-skk | GTK3 / Qt6 / Chromium / Firefox / Electron、2 出力の候補の窓、使い心地(S6b) |
| 2 VK の判定 | 判定試験(偽の IM と本物の fcitx5) | S6b で記録 |
| 3 復帰 | 偽物で各 100 回、L3 | 各 10 回以上(S6a) |
| 4 クリップボード | e2e | 普段のマネージャ(S5) |
| 5 マウスルック | 試験のクライアント | ゲーム(S5) |
| 6 混在スケール | L3、L2 の churn、L3 の台帳 | 3 枚の目視(S5a、S5)、churn(S6a) |
| 7 HDR の持続 | L2 | S6a |
| 8 日常 | なし | U4 |

- ユーザーの機械にしかないもの: 本物の libinput の装置、3 枚のモニタの KMS(帯域、PLL、DP-2 の 144 Hz)、本物の hotplug / DPMS / suspend、DP の deep sleep、HDMI-A-2 の揺れ、ゲーム、ユーザーの SKK の規則。

### 6.3 不変条件と許容差

- wm: フォーカスはマップ済みか無し、重なりはマップ済みの置換、死んだ ID なし、どの窓も到達可能(3 の 13。見えるかも数える)。
- 隙間: 物理の画素で完全一致。台帳: 同じ出力の集合で基準線。期限: ManualClock で正確に、e2e は数だけ。入力の e2e は時間で待たず、roundtrip とログの印で待つ。

### 6.4 e2e の入力の注入

- headless sway の中のネストの kokeWM に、`testkit::host_input`(4.11 の守り)が仮想の装置を作る。keymap は jp。kokeWM はホストの keymap を捨てて自分の xkb で読む。sway も keyboard-shortcuts-inhibit を持つので、Mod は Super で試す。
- シナリオ: `nested_input_basic`、`nested_focus_move`、`nested_popup_menu`、`nested_clipboard`、`nested_dnd`、`nested_satellite`、`nested_lock`(試験の locker)、`nested_layer`、`nested_pointer_lock`、`nested_policy_cs`、`nested_ime_skk`、`nested_scale_churn`、`nested_no_secret_in_log`(打った印がログに出ない)。

### 6.5 安全

- e2e の fcitx5、cliphist、gtk4-demo は `Sandbox` の中だけ(ユーザーの `user.dict` と設定に触れない。`-r` も Sandbox の中だけ)。
- satellite の試験は 90 以上の番号で、3 の 37 の規則でソケットを扱う(ロックのない生きた X を壊さない)。
- 仮想の装置は検査したハーネスの sway にだけ。uinput と evdev への書き込みは禁止(5 章)。
- swaylock、swayidle、rtcwake、`systemctl suspend` はセッションでだけ。dotnet は `capped.sh` の下で。
- `desktop-fingerprint.sh` の差で止める。ログには秘密を書かない(3 の 40)。

## 7. ユーザーのセッション

### 7.0 共通

- 手順書はスマートフォンで読める形で送る(SendUserFile)。各 TTY のセッションの前に関門(候補のビルドを `target/tty-subject` に凍結(S6a から session のプロファイルで `target/tty-subject/session/` に。15.9)、C# のホストも `target/tty-subject/policy/` に、`--dry-run` と `kokewm --check-config` が通る)。
- 抜け方: `Mod+Shift+E` を 2 回(終了)、Ctrl+Alt+F2(Wayfire へ)。Ctrl+Alt+F2 が 2 秒で効かなければ kokeWM は固まっている: SysRq+R → Ctrl+Alt+F4。**SysRq+R の後は kokeWM に打たない**(キーが VT3 にも溜まる)ですぐ Ctrl+C。スクリプトは実行ごとの外側の `timeout` を残し、実行ごとと終わりに入力を flush する。
- 試験の `config.toml` と `outputs.toml` はセッションで 1 つの `--config-dir` に置く(`--save` もそこへ)。ユーザーの設定は U4 だけ。
- 1 つしか起動できないアプリは使い捨てのプロファイルで(`firefox --no-remote --profile <run>/ff`、`thunderbird --no-remote --profile …`、`chromium --user-data-dir=<run>/chromium`、Electron は `--user-data-dir`)。前の検査は本物のプロファイルで動いているものを断る。IME の確認は手元の試験のページ(textarea)で。
- 事前に伝えること: 起動のたびに 3 枚が modeset で数秒暗くなる。VT の往復で Wayfire は出力を作り直す。

### 7.1 U3(任意。ネスト、20–30 分。CP-M2-1 の後)

- `scripts/nested-run.sh --interactive`: Wayfire の中の kokeWM で foot、gtk4-demo、firefox(使い捨て)、thunar。Mod は Super(Wayfire の shortcuts-inhibit)。
- 見ること: jp で打てる、フォーカス、Super+ドラッグ、SSD、リサイズ、メニュー、カーソル、設定にバインドを足すとすぐ効く、Alt+Tab が kokeWM に届く。
- 問い: 移動とリサイズの感触、既定のバインド(付録 A)、SSD の見た目。

### 7.2 S5a(TTY、20–30 分。CP-M2-2 の後)

- `--tty-check` で 3 出力と EDID の識別の一致を出す(先に sysfs の EDID で `outputs.toml` を確かめておく)。
- 3 出力を 60 Hz で 60 秒、DP-2 を 144 Hz にして 60 秒。foot に打つ、バインドで VT の往復、Mod+Shift+E を 2 回で終わる。
- 見ること: modeset が通るか、境目、カーソル、入力。だめなら止める点(2.3)。

### 7.3 S5(TTY、60–75 分。CP-M2-3 の後)

| 実行 | 内容 | 見ること |
|---|---|---|
| s5-desk | 3 出力(DP-2 は 144 Hz の 1.5)、waybar、mako、alacritty / foot、firefox と chromium(使い捨て)、thunar、dolphin、cliphist(`-db-path <run>/…`)、swaylock。20 分(ユーザーが望めば長く、時刻つきのメモ) | 境目、くっきり、カーソル、メニュー、移動とリサイズ、バインド、VT の往復(3 回)、クリップボード、lock と解除、通知 |
| s5-x | xterm、xeyes、ユーザーの X のアプリ | satellite が最初の接続で起きる、打てる |
| s5-game | ネイティブの Wayland のゲーム(決めること 9)、X のゲーム(記録だけ) | マウスルック |

- S5 の設定: IME は切、DPMS は切(O5 は後)、swayidle はなし。前の検査: VR を止める。
- 記録: resume の遅延の stats、出力ごとの取りこぼし、libinput の装置、DP-2 の 144 Hz の歩調。

### 7.4 U3b(任意。ネストの IME、15 分。CP-M2-7 の後)

- ネストの kokeWM で、`~/.config/fcitx5` と `~/.local/share/fcitx5` の**写し**を使う fcitx5-skk(専用のバス)。foot、gtk4-demo、使い捨ての firefox。
- 見ること: ユーザーの規則で打てる、候補の窓、メニュー、再起動。

### 7.5 S6a(TTY、60–75 分。CP-M2-5 と列 F の後)

| 実行 | 内容 | 見ること |
|---|---|---|
| s6-vt | `--tty-vt-roundtrip` で 10 回 + バインドで 2 回 | `census after resume changes=[]` が 12 回 |
| s6-suspend | 10 回(下の手順) | 起きるたびに全出力が描く、保留のフリップで終わらない、census |
| s6-dpms | `kokectl output '*' power off` → 5 秒 → on を 10 回、DP-2 だけを 10 回。マウスとキーボードに触らない | 点くまでの時間、HDR の色、deep sleep を抜去とみなさない |
| s6-hotplug | DP-4 の電源ボタンを 3 回、AV アンプ(HDMI-A-2)を 2 回、それから DP-4 のケーブルを 1 回だけ抜き、約 10 秒後に挿す(端子が傷むので抜き差しはこの 1 回。2026-10-07 のユーザーの求め) | 電源ボタンとアンプでは窓が動かない(DP-4 は電源ボタンで切ってもつながったままか 1 秒未満の flap、アンプは約 2 秒の flap で、5 秒の落ち着きが吸う。HDMI-A-2 は INFO「other facts of the same monitor」で出力を作り直さない)、抜いた 1 回で窓が移って戻る(要約の「monitors gone: 1, come: 1」)、アンプの後に HDMI の絵が戻る、debounce、census(15.10) |
| s6-scale | `kokectl output DP-2 scale` を 1.0–2.0 で 4 周、DP-4 で 1 周 | 隙間なし、到達可能、カーソル、census |
| s6-hdr | DP-2 を 60 Hz にして `hdr on --save`、終えて起動し直す、`hdr off --save`。144 Hz の `hdr on` は断られる。任意: 規則を設定で外し、144 Hz の HDR で KMS が何をするか(bpc)を記録 | 起動で HDR が戻る、SDR の白、理由つきの拒否 |
| s6-media | mpv(60 fps)、vkcube。10 分 | 歩調、presentation の時刻、fifo。mpv の `DS: 比/delayed`: 比は窓の出力の refresh と動画の比(60 Hz の出力で 1.0、DP-2 で 2.4。境目にかかる間も)、delayed は止めている間に毎秒 0.25 ほどまでと窓の出力が変わるたびに 1–2。`V:` が実時間に沿う(600 秒で約 595 秒)。終了コード 0 と `census=ok`、mpv が kokeWM の終了で終わる(15.10) |

- suspend の手順: 前の検査で block の sleep の inhibitor があれば始めない(WiVRn と wayvr を止める)。kokeWM の前に `sudo -v`、裏で `sudo -n -v` を回して保ち、`sudo -n` で早く失敗する。root で走るのは `rtcwake -m no -s 20` だけ(G-S6a で見直す)。S6 の設定に before-sleep の lock はない(1 回だけ lock を入れて試す)。1 回ごとに約 1 分、ssh とエージェントは届かない。

### 7.6 S6b(TTY、45–60 分。CP-M2-6 と CP-M2-7 の後)

| 実行 | 内容 | 見ること |
|---|---|---|
| s6-ime | fcitx5-skk(設定と `user.dict` の**写し**を `XDG_CONFIG_HOME` / `XDG_DATA_HOME` に)で foot、gtk4-demo、thunderbird、dolphin、firefox、chromium、Electron(どれも使い捨て)、試験のページ | 確定、候補の窓(DP-2 と DP-4)、IME 中の右クリックのメニュー、`kokectl ime restart` の後、押しっぱなし、再変換の扱い(決めること 8) |
| s6-policy | C# の既定のポリシーで普段の操作、workspace、C# を pid ファイルで kill → 自動で戻る | 窓が動かない、戻ると全状態、期限の数、workspace 2 で落ちても全窓に届く |

### 7.7 U4(日常の試用、半日以上)

- 形は決めること 10。ユーザーの設定(`config.toml` と `outputs.toml` は WF から作った案を見せて決めてもらう)。
- ログは `target/` の下のディスク(`/tmp` は使わない)。`--stats` は間引くか切。kokeWM が 15 分ごとと正常な終了で census をログに出す(8 時間のソークの代わりの曲線。3 の 41)。U4 のログはコミットしない。
- 落ちたら全クライアントが終わる(端末も)。`coredumpctl` の見方を手順書に。終了は Mod+Shift+E を 2 回。U4 用の抜け方の一覧を別に書く。
- 足りないもの(キャプチャ、画面共有、タスクバー、portal の一部)は M3 / M6 と伝える。
- 判定: ユーザーが「普段の作業ができた」と言えるか。言えなければ、足りないものを M2 の残りにするか後にするかを決める。

## 8. リスク

| リスク | 影響 | 対策 |
|---|---|---|
| im-v2 を日常で使ったことがない | 高 | 段階 0 の X3 の煙、e2e、U3b、S6b。止める点 |
| IM の VK が押したままのキーを返すと飲まれる / Smithay の VK が台帳と grab を通らない | 高 | 自前の VK と 3 の 4 の経路、I4 の試験 |
| 保留した入力の修飾子が壊れる | 高 | 生の事象を Smithay の前に保留(3 の 2)、W2 の Shift+a |
| 試験がデスクトップに入力する、fcitx5 の辞書を書く、X のソケットを消す | 高 | Sandbox、`host_input` の守り、uinput の禁止、X のソケットの規則、fingerprint |
| U4 と S6b がデスクトップの Wayfire とバス、fcitx5、環境を取り合う | 高 | 決めること 10、import は既定で切、写しの設定 |
| 起床の後の保留のフリップ | 高 | N refresh を待ってから `abandon_flip`、遅れて来る / 来ないの両方の試験 |
| 3 出力の modeset が帯域や PLL で断られる | 中 | 自前の調停と戻し、implicit で 1 回、S5a で早く見る |
| DP-2 の 144 Hz の HDR | 低 | 規則で断る(M5)。S6a で任意の記録 |
| 色の Apply のブロック(最大 445 ms) | 低 | 手動の切り替えだけ |
| HDMI-A-2 の HPD の揺れ | 中 | 駆動して debounce |
| DP の deep sleep が抜去に見える | 中 | 電源を切った出力の切断は保留 |
| VT の往復の後の押しっぱなし | 中 | libinput の suspend、release を `KeyboardHandle::input` で(B5) |
| lock 中にフォーカスやキーが漏れる | 中 | 3 の 7、D3 と I3 の試験 |
| C# に落ちた後で隠れた窓に届かない | 中 | 3 の 12–13、W2 の試験 |
| keymap の誤りでキーボードを失う | 中 | 3 の 8 |
| ネストの Mod がホストとぶつかる | 中 | ホストの shortcuts-inhibit、拒否リスト |
| ログやコミットした証拠に秘密が残る | 中 | 3 の 40、印の e2e |
| U4 で OOM が kokeWM を選ぶ | 中 | 5 章の U4 の規則 |
| suspend が inhibitor や sudo で止まる | 中 | 7.5 の手順 |
| kokewm-core の並行の作業がぶつかる | 中 | 同時に 2–3 人、継ぎ目を先に、暦に余裕 |
| 契約が C# の後で変わる | 中 | `.proto` を A3 で、CP-M2-1 の観点、W5 |
| `State` が神のオブジェクトになる | 中 | `app::globals`、純粋な部品、`BackendControl` |
| 範囲が大きく見積りを超える | 高 | CP、予備、削る順(2.3) |

## 9. 見積り

| 段階 | 集中作業 |
|---|---|
| 0 準備、スパイク(X1–X3)、継ぎ目、安全の道具 | 0.75–1 週 |
| 1 操作の芯(+ `Outputs`、1 出力の fractional、koke-timing の純粋部) | 3.25–4.25 週 |
| 2 TTY と複数出力(+ 出力の構成の経路と `outputs.toml` の読み) | 2.5–3 週 |
| 3 日常のプロトコルと周辺プロセス(+ 自前の idle-notify、IPC の骨) | 2.5–3 週 |
| F フレームと同期 | 0.75–1.25 週 |
| 5 出力の実行中の変更と復帰 | 1.5–2 週 |
| 6 C# のポリシー | 2–3 週 |
| 7 IME(自前の VK を本線に) | 2.5–3.5 週 |
| 8 セッション、試用、解析、文書 | 0.5–1 週 |
| 計 | **16.25–22 週** + 予備 0.5–1.5 週 |

- 設計書の 9–12 週から増えた 7.25–10 週: C# 2–3、ネストの入力 0.5–1、試験の基盤 1、複数出力の TTY と自前の調停 1–1.5、日常の部品(DnD、環境、lock の描画、起床、カーソル)1–1.5、自前の idle-notify と VK 0.75–1、安全の道具と段階 0 の広がり 1。
- 予備を使う枝: 自前の調停が実機で立たない、X3 で im-v1 のバックエンドが要る、F6 で shm の写しを直す、VK の閾値に届かない。
- エージェント: 較正(集中作業 1 週あたり 4–5 時間)で 65–110 時間、kokewm-core の衝突で 20–30 % 足して 80–140 時間、暦で 7–12 日と、セッション、U4、回答の待ち。
- 合計: M2 の末は 32–44 週目(予備込み)、M0–M6 は 54–74 週。設計書 v0.5 の注で直す。

## 10. ADR と文書

- **ADR-017(新)入力とキーの所有**(IME の中継を含む): `InputEvent`、保留、KeyRouter の段と台帳の範囲(設計書の `ime` から移した)、バインドの層と優先、緊急の組と lock の規則、IM の grab を Smithay の枠に入れないこと、popup の grab、自前の VK と keymap の規則、Relay とシェル、fcitx5 の特権と再起動の順、ネストの入力の転送(ADR-013 決定 12 を閉じる)。
- **ADR-018(新)ポリシーの契約**: `.proto` が唯一のスキーマ、決定点 3 つと期限、`Failover`、Unresponsive、全状態、ID、wire、`budget_ms`、検査、`bridge`、`txn`、バインドの宣言、UI の木の予約。設計書の「期限切れの意味論(M7+)」を置き換える。
- **ADR-019(新)出力の構成、hotplug、復帰、フレームの時計**: `DesiredOutputs`、`plan` の 4 つ、自前の調停(全体の TEST なし)、プロファイルと識別、debounce、DPMS、起床と `abandon_flip`、`FrameClock` と `callback_due`、presentation、fifo / commit-timing、drm-syncobj。
- **ADR-020(新)プロセス、設定、IPC**: `Supervisor` と `RestartMode`、`ClientCaps`、socketpair、satellite と X のソケット、環境と import、`config.toml`、`outputs.toml`、再読込、koke-ipc、kokectl、ログの規則。
- 追記: ADR-005(台帳のキー、出力の集合が変わるときの基準線)、ADR-007(契約の区分、辺、依存)、ADR-008(`DesiredOutputs`、hotplug、DPMS、起床、kokectl の HDR、60 Hz の規則)、ADR-009(本物のカーソル)、ADR-011(`PowerOn`、`HeadsChanged`、`Woke`)、ADR-012(`ScaleSelector`、`from_f64_rounded`、`repack`)、ADR-013(入力の転送、shortcuts-inhibit、ホストの presentation)、ADR-015(drm-syncobj、M-FENCE-DEVICE)、ADR-016(複数出力、入力、終了のバインド、AllOff をやめる)。ステータスは変えない(P1 は後)。
- `docs/adr/README.md` の「期限切れの意味論(M7+)」の行を ADR-018 に。`docs/architecture.md`。設計書 v0.5 の注: §5.1、§5.3、§6.1(VK は自前)、§6.8、§8(見積り、前に出したもの)、§10、changelog。

## 11. 後に回すこと

- **M3**: キャプチャとポータル、xdg-foreign v1、headless のバックエンド、zbus(logind の delay inhibitor)、security-context(shortcuts-inhibit の扱いの申し送りつき)、wtype の keymap。
- **M4**: SSD の角丸と影。
- **M5**: VRR、カーソルプレーン、直接スキャンアウトと tranche(surface ごとの dmabuf feedback)、DP-2 の 144 Hz の HDR、drm-rs で組む全体の TEST、per-pass のタイムスタンプ。
- **M6**: wlr-output-management / power、foreign-toplevel、ext-workspace、UI の木の装飾、IPC のイベントの購読。
- **決めること次第**: デバイスロストからの復帰、wlcs、8 時間のソーク、修飾子だけのバインド、im-v1 のバックエンド、駆動しない出力の状態(HDMI-A-2 の実験)。
- **ネスト**: 複数のホストの窓、ホストの explicit sync、ホストの pointer lock。
- **別の作業**: Smithay の `wl_shm_pool.resize(0)` の panic、libseat の `unwrap`。

## 12. ユーザーに決めてもらうこと(【承認済み 2026-10-03】1–10 すべて推奨どおり)

- ユーザーの答え(2026-10-03): 1、2、4、5、7、8、9 は推奨どおり。3 は (a)(`dotnet restore` に一度だけネットを許し、版を固定、以後は `--no-restore`)。6 は (a)(WF と同じ出力ごとの 4×3)。10 は (a)(kokeWM だけのセッション)。

ここにないもの(設定は TOML、IPC は JSON lines、crate と依存、期限の値、SDK の範囲、DPMS と suspend、自前の VK、デバイスロスト、ソーク、wlcs、進め方、完了の文書、kanshi、見積り、security-context)は 3 章で裁定し、13 章に一行ずつ記した。

1. **ネストのホストの入力の転送**: キーボードとポインタを転送し、Mod は Super でホストに shortcuts-inhibit を求める(効かなければ Alt)。【推奨: 入れる(+0.5–1 週)。headless の e2e で本物の入力の経路と fcitx5 を試せ、U3 で TTY と同じバインドを試せる】
2. **段階の順とセッション**: 0 → 1 → 2 → S5a → 3 → S5 → 5(列 F は並行)→ S6a、6 と 7 は並行 → S6b → U4。セッションは U3(任意)、S5a、S5、U3b(任意)、S6a、S6b、U4。【推奨: このとおり】
3. **Google.Protobuf の入手**: (a) `dotnet restore` に一度だけネットを許す、(b) ユーザーが nupkg を置く。【推奨: (a)。版を固定し、以後は `--no-restore`】
4. **既定のバインド**: WF に合わせる(付録 A。Alt+Tab、Super+Up / Down、Alt+Super+F、Super+Shift+Esc、alacritty、wofi など)。修飾子だけのバインドは作らない。primary selection は off。【推奨: このとおり】
5. **SSD の既定**: クライアントの希望に従い、希望がなければ (a) CSD(WF の `preferred_decoration_mode = client`)、(b) SSD。【推奨: (a)。見慣れた見た目のまま。SSD は希望するクライアントに】
6. **workspace**(C# の既定のポリシー): (a) WF と同じ出力ごとの 4×3(Ctrl+Super+矢印、Ctrl+Shift+Super+矢印で窓と、expo なし)+3–4 日、(b) 全出力で 1–9(Mod+数字)+2–3 日、(c) M2 では作らない。【推奨: (a)。手の癖のまま U4 に入れる。C# が遅れれば U4 は workspace なしで始める】
7. **出力の抜去**: 窓を残りの出力へ移し、同じモニタが戻れば元の位置へ(ポリシーが `home` から戻す)。【推奨: 移す】
8. **日本語入力の完了条件**: (a) 再変換を surrounding text と delete_surrounding の試験と普段の SKK の操作に読み替える、(b) mozc を入れて再変換を試す。【推奨: (a)】
9. **マウスルックのゲーム**: S5 で使うネイティブの Wayland のゲーム。Steam が要るなら、S5 の前に Wayfire の Steam を終える。【推奨: Steam の要らないものから 1 つ】
10. **U4 の形**: (a) Wayfire からログアウトし、kokeWM だけのセッション(本物のバス、import を入れ、portal の見本を入れる。戻り道は VT のログインで Wayfire を起動。エージェントは kokeWM の中で起動し直す)、(b) Wayfire を VT2 に残し、fcitx5、firefox、thunderbird、steam、Electron を Wayfire で終え、portal を起動し直し、systemd の環境を保存して終わりで戻す。【推奨: (a)。2 つのセッションでバス、portal、fcitx5、プロファイルを分けるのは壊れやすく、(b) の手順の誤りが U4 の判定を汚す】

## 13. 改訂の記録(第 0 版 → 第 1 版)

レビューの番号: F = 事実と実現性、S = 範囲と順序と見積り、A = 設計、R = 危険とセッション。どれも源(Smithay、kokeWM、WF、システムの読むだけの問い合わせ)で確かめた。

**採ったもの(場所)**
- 入力: F1(3 の 4、I4)、F2 と A5(3 の 2、`HoldQueue`、W2)、A6(3 の 2 の台帳の範囲)、F10(3 の 3、A5、I3)、A4(3 の 5)、A13(4.8)、A14 と R17c(3 の 36、4.8)、R12(3 の 8)、S7 と R13(3 の 6、A9)、F17(4.10)、A22(3 の 1)、S11(A1 を小さく、段を各段階へ)。
- ポリシーと WM: A1(3 の 10)、A2(3 の 9)、A3(3 の 11)、S8(3 の 9。Interactive は非同期、A4 は A3 の決定を待たない)、A9(3 の 15)、A10(3 の 14。大きさを変える束に絞った)、A11(3 の 13、O4)、A12 と R10(3 の 12–13、W2)、A23(3 の 12)、S9(W5)、A21(3 の 16、3 の 31)、R5(3 の 7、D3、I3)、A7(3 の 20)。
- 出力: F4(3 の 22。X4 をスパイクから裁定へ)、F5(3 の 24、O8、s6-hdr)、F6(3 の 27、O6)、A8(3 の 24。全体の TEST の部分は下)、A16(3 の 25)、F11(4.6、D3)、F16(1.3、付録 B)、F18 と S1(O1 と O2a を段階 2 へ)、S19 と R19(s5-undriven をやめ、vkms は使わないと明記)。
- 時計と同期: F3(3 の 30、D4)、F12 と S10(3 の 34。F5 をやめた)、F13 と A15(3 の 32)、S2(F1a を段階 1 へ)。
- プロセスと環境: F7 と R4(3 の 37、決めること 10、D9)、A17(3 の 36)、A18(3 の 35)、F8(3 の 35 の M3 への申し送り)、R9(3 の 37、D8)、S6 の portal(D9)。
- 設定と依存: F14(3 の 39、W1)、F15(3 の 39、P3)、A20(4.1、3 の 9、4.9)、A19(4.6 の `app::globals`)、R11(3 の 38、7.0、7.3、W7)。
- 順序と見積り: S3(A0)、S4(X3 を段階 0 へ、I1 を波 2 へ)、S5 と R6(S5a、S5 から段階 4 を外し s5-media を S6a へ)、S12(P2 を絞る、段階 0 を 0.75–1 週)、S13(予備と内訳の一致、VK を本線に)、S14(同時の作業者、IME を C# より先に、U4 は FloatingPolicy でも)、S15(決めることを 10 に、ADR を 4 つに、P1 は後のまま)、S16(B5)、S17(A13 を段階 1 へ。kokectl の骨は D10)、S18 と F20(依存の辺)、S20(削る順、半日以上)。
- 既定と運用: S6(付録 A、決めること 4–6、3 の 26 の組み込みの DPMS)、R1 と R2(4.11、P5、5 章、6.5)、R3(7.0、決めること 9)、R7(7.5)、R8(7.0)、R14(3 の 40、I7)、R15(5 章)、R16(P5)、R17(U3b、S6a / S6b を別の関門に、写しの設定、S5 の設定、手順の細部)、R18(7.7)。
- F19(I6)。

**採らなかったもの、変えて採ったもの**
- F9 の「駆動しない出力の状態(`unmanaged`、`StartState::Unchanged`、`activate(false)`)を足す」: 採らない。食い違いの元の s5-undriven をやめたので要らない(S19 / R19)。ユーザーは HDMI-A-2 を毎日駆動していて、揺れは debounce で受ける。実験は 11 章へ。
- A8 の「X4 の方式で全体の TEST を 1 回」と「コネクタの色の性質を入れた TEST_ONLY で 144 Hz の `hdr on` を前もって断る」: 採らない。Smithay に装置全体の TEST はなく(F4)、i915 は bpc を下げて TEST を通しそうなので、TEST では断れない(F5)。断るのは規則にした。`DesiredOutputs`、`plan` を分けること、`Power` の段、色の失敗の扱いは採った。
- R4 の推奨「(b) Wayfire を残す」: 推奨は (a) にした(決めること 10)。選べるように (b) も残した。理由は 12 章。
- S17 の「kokectl の骨を段階 1 に」: 段階 3(D10)にした。段階 1 は最も長く、census と再読込は e2e のログと設定の見張りで足りる。
- A18 の「特権の子だけ socketpair」: 採ったが、X3 で fcitx5 が接続を複数開くと分かれば、生きている子の pid で印をつける道を足した(socketpair だけでは 2 本目の接続が普通のクライアントになる)。
- A10 の「`wm::txn` をすべての命令に」: 大きさを変える束だけにした(移動と重なりだけなら ack を待つ理由がなく、実装の範囲を抑える)。
- A13 の VK の keymap の (a) / (b): どちらでもなく「当てずに seat の keymap で読み、違えば 1 回 WARN」にした。IM の VK のキーは seat の keymap の上で `input_forward` するので (b) の全クライアントへの churn は要らず、(a) の「断る」はユーザーの jp だけの使い方では起きない。wtype の keymap は M3。
- R6 の「sysfs の EDID をそのまま試験に置く」: シリアルを伏せて置く(木に機器の固有の番号を残さない)。
- R14 の「keycode もどのレベルでも書かない」: 採った。バインドの ID と修飾子の印は書いてよいとした(試験の同期点に要る)。
- F13 の別案「koke-timing に tracing を許す」: 採らない。L0 を純粋に保ち、診断の事象を返す案にした。
- S15 の「完了の文書(P1)を段階 0 に入れない」: 採った。第 0 版の決めること 20 の理由(追記の前に確定させたい)は、ステータスを変えずに追記できるので弱い。

## 14. 段階 0 の結果(2026-10-04)

段階 0 はワークフロー 1 本で回した(P2 と P3–P5 はそれぞれ実装 → レビュー → 直し、X1–X3 は並べて)。P2 と P3–P5 の差分は worktree から `m2` に取り込み、`check.sh` と `check-gpu.sh` を通した。止める点(2.3)にはどれも当たらない。

### 14.1 P0–P5

- **P0**: 546602b(計画の第 1 版とユーザーの決定)。**P1** は後のまま。
- **P2 継ぎ目**: 4.2–4.11 の型のとおり。新しい crate `koke-policy`(契約だけ、依存なし。`wire` は W1)と `proto/kokewm/policy/v1/policy.proto`(protoc 36.1 で検査)。製品の振る舞いは M1 と同じ。まだ使わない項目は `expect(dead_code)` に使う段階を書いた。レビューで直したこと:
  - **バインドの層**: `BindingTable::insert` は、持ち主が同じか強い層のときだけ断る。強い層が来たら弱いバインドを押し出して返す(ポリシーに知らせるため)。照合は `BindingTable::find` で層ごとに、層の中では修飾を当てた keysym、次に 1 段目の keysym の順(jp の `Super+Shift+2` で、設定の `Mod+Shift+2` がポリシーの `Mod+Shift+quotedbl` に負けない)。
  - **`plan()`**: `KmsStep::Enable` を受ける出力には、色が変わらなくても `ColorStep` を足す(モードを変えると head を作り直すので。3 の 22 と 3 の 24)。
  - **`Failover` の期限**: 「決めた」はポートが受け取った時刻で、`poll(now)` は時刻を戻さない。期限を過ぎた順に、その期限までに受けた主の答えを先に取り、無ければ代わりの答えを出す。期限の後に着いた答えは、いつ poll しても捨てる(期限ちょうどは間に合う)。W1 の `Remote` と `Arbiter` は、poll された `now` より後に受けたものを返さない。
  - `ControlError` は backend の型を持たない(`Refused(Box<dyn Error + Send + Sync>)`)。`BackendControl` の終了は `request_exit`(両方の app に `exit()` が既にあるため)。
  - `.proto` は `Event` と `Command` のフィールド番号 100–199 を UI の木に予約した(C7、ADR-018)。
- **P3**: ADR-007 の追記(契約の区分)。`check-deps.sh` の `allowed` と `external` に M2 の行(koke-policy、koke-ipc、koke-timing、kokectl。crate は使う段階で作る)、契約の区分に L0 の禁止、koke-policy の `contract` が prost を名指さない検査。版は `[workspace.dependencies]`(xcursor 0.3.11、toml 1.1.6、serde 1.0.228、serde_json 1.0.149、prost / prost-build 0.14.4。どれもオフラインで解決)。kokewm-core の rustix に `net`。
- **P4**: census の並行の 2 つの試験を決定的にした(`cfg(test)` の止め所。書きの門を外すと片方だけ、読みの門を外すともう片方だけが落ちる)。
- **P5 安全の道具**: `testkit::Sandbox`(HOME、XDG、専用のバス。`check` は `WAYLAND_SOCKET` を断り、砂箱の外の `WAYLAND_DISPLAY` と、`:N`(N ≥ 90)でない `DISPLAY` を断る)、`testkit::host_input`(絶対パスのソケットに、`SO_PEERCRED` の pid が自分の起動したホストのときだけつなぐ。デスクトップの runtime のディレクトリと、それを含むディレクトリは、つなぐ前に断る)、`scripts/check-forbidden.sh`(`check.sh` から。target と .git の外の全体を、コードと設定とビルドのファイルと `#!` のファイルで見る(Rust の doc コメントのフェンスの中もコード)。`docs/research/evidence` のスパイクも)、`scripts/desktop-fingerprint.sh`(読むだけ。読めなければ終了コード 2 で何も出さない)。e2e のハーネスは `Sandbox` を使う。
- **取り込みで直したこと**: P5 の禁止の grep が、P2 の `input/keys.rs` の変数名 `evdev`(xkb の keycode − 8)に当たった。変数の名前を `key` にした(grep は変えていない)。
- **CP-M2-0 のレビューで直したこと**:
  - `BindingSpec::parse` は、修飾キーやロックのキーそのものを keysym 名で書いたもの(`Super_L`、`Mod+Shift_L`、`ISO_Level3_Shift`、`Caps_Lock`。大文字小文字を問わない)も `ModifiersOnly` で断る(3 の 5。これまでは名前の `Super` などだけを断り、`Super_L` を修飾なしのキーとして受けていた)。
  - `check-forbidden.sh` は X の XTest(xdotool、xte、libXtst と x11rb の `xtest`)も落とし、make のファイルと MSBuild のファイル(`.csproj`、`.props`、`.targets`。`<Exec>` が `check-cs.sh` のビルドで走る)も見る。Rust の doc コメントのフェンスの中は doctest として `cargo test` が走らせるので、コードとして見る(フェンスの外の文章はコメントのまま)。`check.sh` は、走らせるものすべてから `WAYLAND_DISPLAY`、`WAYLAND_SOCKET`、`DISPLAY`、`DBUS_SESSION_BUS_ADDRESS` を外す(grep とは別の 2 つ目の守り)。dotool、wlrctl、uhid、enigo と `Cargo.lock` は見ない(入っていない、root だけ、オフラインで手に入らない。仮想キーボードの client は `host_input` とスパイクの `SO_PEERCRED` の守りが受け持つ)。

### 14.2 X1: e2e の入力の注入(`docs/research/evidence/m2-x1/`)

- **判定**: sway の `zwlr_virtual_pointer_v1`(v2)と `zwp_virtual_keyboard_v1`(v1)で入れられる。A10 はこれを使う(6.4)。
- **A9 が A10 の前提**: 今のネストの kokeWM はホストの `wl_seat` を bind しない(s5 で事象が 0)。A9 で `wl_seat` v8 を bind し、capability の変化(遅れて来る、消える)で pointer と keyboard を作る。**装置を消すと sway は同じ surface に `leave` を 2 回送る**ので、leave は冪等に。遅れて来る装置と 2 回の leave に e2e を 1 つずつ。
- **A10 の形**: `testkit::host_input` の中の Rust の wayland-client(wayland-protocols-wlr と -misc の client の feature を dev-dependencies と check-deps に)。HeadlessSway ごとに仮想のポインタとキーボードを 1 つずつ、kokeWM の前に作り、キーボードを作ったらすぐ xkbcommon で作った `us` の keymap を送る(keymap の前のキーはプロトコルのエラー)。modifiers はキーから導かれないので、修飾キーには同じ keymap の xkb_state の mask で `modifiers` を添える。`motion_absolute` の extent はレイアウト ×256、事象ごとに `frame`、ホイールは `axis_discrete`(v8 には `axis_value120`)。keycode は evdev の値のまま。手順ごとに `wl_display.sync` し、観測を期限で待つ。

### 14.3 X2: C# の wire(`docs/research/evidence/m2-x2/`)

- **判定**: 止める点(p99 > 20 ms)に当たらない。往復の p99 は 27 µs(ping)– 36 µs(manage)、全 CPU の負荷の下でも 1.9 ms。最も遅い 1 回は 1 MiB に近い全状態の 12.1 ms。
- **版**: Google.Protobuf `[3.36.2]`(ネットの restore は決定 3 の (a) の 1 回だけ、以後は `--no-restore`)、.NET SDK 10.0.112(`global.json`)、protoc 36.1。protoc と Google.Protobuf は同じ 36.x / 3.36.x にそろえる。
- **期限の値(3 の 9 の `budget_ms` と 4.7 の Remote)**: handshake(spawn → Hello)5 s、外れたら Supervisor の数えでは落ちたもの。ping 1 s ごと。`budget_ms` は Manage 100 ms、Callback 50 ms、Activate 100 ms。既定のポリシーの計算と GC は W5 / W7 で測り直す。
- **W1 へ**: varint の前置きは自前で覗く(1 MiB なら 3 バイトまで。3 バイト目に継続の bit があればすぐ断る。prost の `decode_length_delimiter` は不完全と不正を分けない)。全状態は(再)接続のときだけ(8000 窓で約 12 ms)。子の端は posix_spawn の dup2 で渡す。
- **W2 へ**: .NET は継いだ fd に close-on-exec を付けない。host が自分で FD_CLOEXEC を付け、Supervisor は EOF に頼らず pidfd の終了で接続を閉じる。
- **W3 へ**: 区切りの読み書きは自前(`ParseDelimitedFrom` は上限がなく 1 バイトずつ読む)。Hello の前にメモリと socketpair の上で warm-up し、Hello を「準備できた」の意味にする(最初の要求の 5–12 ms の山が 0.1 ms になる。起動は約 74 ms)。生成した `.g.cs` はコミットして検査で作り直して比べる。`check-cs.sh` の作り方は証拠の README のとおり(リポジトリの `nuget.config` は全ソースを消して nuget.org だけ。ユーザーの `NuGet.Config` には資格情報つきの私的なフィードがある)。

### 14.4 X3: fcitx5 の im-v2(`docs/research/evidence/m2-x3/`)

- **判定**: 止める点に当たらない。fcitx5 5.1.22 + fcitx5-skk 5.1.11 は sway 1.12 の im-v2 で `日本語` と候補の選択(`寛治`)を確定し、リピートと修飾が効く。im-v1 のバックエンドは要らない(11 章の「決めること次第」のまま)。
- **3 の 35**: fcitx5 の Wayland の接続は `WAYLAND_SOCKET` だけでも 1 つ。socketpair で足り、pid での代わりは作らない。
- **3 の 4 の直し(I4)**: 「seat がすでにその keycode を押しているか」で VK のキーを分けると誤る。fcitx5 は、転送したキーの VK の release を、物理の release が grab へ行った**後で**送る。I4 は次のとおりにする(ADR-017 に書く)。
  - VK の press のとき分ける(物理を押している間に来る): seat が押していれば KeyRouter の台帳に「VK の転送」として記録して `input_forward`、そうでなければ `input_from_source(Auxiliary)`。
  - **VK の release は、その VK の press と同じ先へ**(VK ごとの keycode の台帳)。
  - **VK の press のない VK の release は捨てる**(smoke で 47 回。飲んだキーのリピートごとにも 1 回)。
  - VK が消えたときの合成の release は、press を受けたクライアントにだけ送り、そのクライアントの `leave` の後は捨てる(sway は新しいフォーカスへ送った)。
  - VK の `modifiers` は、受けたばかりの grab の modifiers の写しなので無視してよい(5.1.22)。
- **I3 へ**: grab の始めごとに本物の keymap、repeat_info、modifiers(押している修飾を含む)を送り、`no_keymap` は送らない(fcitx5 は待ってしまう。3 の 8)。変わったら keymap と repeat_info を送り直す。activate ごとに新しい grab と VK が来て deactivate で離される。grab の前に press がクライアントへ届いたキーの release はクライアントへ(3 の 2)。IM が死んだら合成の release、text-input の leave、新しい IM で enter。fcitx5 は `get_input_popup_surface` に同じ wl_surface を使い回す。
- **判定の試験 (a)(c) の基準線**: sway では foot が keymap を smoke で 2、held で 17 受けた。im-v2 では fcitx5 のレイアウトの切り替えで VK の keymap は揺れない。kokeWM は本当の変化の分の外に 0。
- **D8(satellite)へ**: fcitx5 は起動の約 10 ms 後に、xcb のアドオンを読む間に**同期で** `DISPLAY` へつなぎ、試みは 1 回。X のサーバが答えないと、その間 fcitx5 の他のすべて(Wayland の処理も)が止まる。satellite は最初の接続にすぐ答えるか、答えられないならすぐ閉じる。

### 14.5 次

段階 1(A0、A1 を先に、F1a を並行)と W1 の wire、W3 の骨、I1。A10 は A9 の後。

## 15. 段階 1 の進み

### 15.1 波 2a(2026-10-04): A0、A1、A3、W1、F1a、W3、I1、A9

実装を先にする進め方(ユーザーの指示、2026-10-04): 項目ごとのレビューと直しの往復をやめ、作業者が試験を先に書いてゲートを回し、統合したものを本体で `check.sh`、`check-gpu.sh`、`check-cs.sh` に通した。レビューは CP-M2-1 で軽く 1 回。

計画と違えたこと、後の項目が知っておくこと:
- **A1**: キーコードでのバインドの書き方は `code:N`(N は xkb の keycode = evdev + 8)。IME のキー(keysym 0xff21–0xff3f)は旗 `ime_key` のあるバインドだけが取り、ポリシーの宣言は旗を持たないので IME のキーを結べない。`repeat_due(now, cx)` は文脈をとり、lock や inhibitor が始まると繰り返しを止める(3 の 7)。リピートの既定は 600 ms / 25 Hz で、遅れた呼び出しは 1 回だけ出す。`BindingTable::new(ModKey)` が Mod を持ち、`declare` が読みと挿入をまとめて理由つきで断る。緊急の組は us / jp の keysym と keycode で予約する(他の配列では keycode の検査が先に勝つ)。
- **A0**: 窓の各 surface は重なる出力すべてに enter し、離れると leave する(map / unmap、配置、最小化と隠す、fullscreen、出力の変化)。隠した窓と最小化した窓はどの出力にも入らない。2 出力の `Fixture::two_outputs()` / `with_outputs`。frame callback と fullscreen は最初の出力のまま(B1、B3)。
- **A3**: `Cascade` をやめ、新しい窓は `Failover<InProcess<FloatingPolicy>>` が置く(最初の commit で Manage を 1 回、初めの configure の前に当てる。答えを待つ遅延は W2)。`wm::Windows`(Stack、Focus と履歴、隠す / 最小化、home、`verify_invariants`)、`koke-policy::check`、`app::policy::bridge`。契約の `World.pointer` は `Point`、`Policy` に既定の `handover()`。A2 までは World のポインタは原点、キーボードの持ち主は lock / layer / grab なしの `effective`、出力は常に `powered`。wm のフォーカスはポリシーに伝えるが、`wl_keyboard` はまだ追わない(A2)。
- **W1**: `.proto` に往復のメッセージ(Hello、Welcome、Ping、Pong、`Answer{seq, reply}`、`ToPolicy`、`FromPolicy`)を足した(既存の番号は変えない)。`Arbiter` は接続の状態と handshake も持ち、期限は要求ごと(`request(kind, budget, now)`)。3 回続けて外すと待っている要求を捨てる。**全状態は(再)接続のときだけで、事象は stack、ポインタ、持ち主、serial を運ばない**: リモートのホストが World を最新に保つ方法は W2 / W4 で決める(CP-M2-0 のレビューで退けた指摘の残り)。
- **W3**: `policy/` の 5 つのプロジェクト(Host はライブラリ、Default が実行ファイル)、`scripts/check-cs.sh`(CP のゲートに加える)。ソケットは環境変数 `KOKE_POLICY_FD` で渡し、ホストは読んだら環境から消して FD_CLOEXEC を付ける。warm-up は使い捨てのポリシーで行う。golden の枠 `05 1A 03 08 AC 02` を Rust と C# で共有。
- **F1a**: 3 つの時計は 1 つの語彙(`ClockEvent` の和、使わない事象は `Poll`)。`FallbackTimer` と `callback_due`(見えれば refresh/2、見えなければ 995 ms)は作ったがつないでいない(B1 が確かめてつなぐ)。時計の診断は `app::clock_log` が書く(tracing の target が変わった)。
- **I1**: enabled は leave / enter をまたいで残す(wlroots と同じ。Chromium の順のため)。有効な text input の enable のし直しは activate を送り直さない(fcitx5 は activate ごとに VK を作る)。4000 バイトを超える文字列は殺さず断って捨てる。text-input の v1 の意味だけ。
- **A9**: ホストの `wl_seat` は v8 まで、capability の変化で装置を作り直し、2 回の leave は無害。キーボードの leave は `KeyboardReset{held: []}`。Mod はホストに seat と inhibitor の manager があれば Super、なければ Alt(Alt の拒否リストは A8 のバインドで)。ホストのカーソルはまだ隠さない(A6)。入力は数えるだけで、`app::input::handle` は A2。e2e は A10。
- **進め方の注意**: 作業者に 1 つの `CARGO_TARGET_DIR` を共有させると、cargo が別の worktree のビルドを新しいものとして使い、別の木の試験を走らせた(A1、A9 が気づいた)。以後は作業者ごとに分け、統合した本体でゲートを回し直す。

### 15.2 波 2b(2026-10-04): A2、A8 + A12、B2 + O2a、O1、D7、D10

ネストの kokeWM がキーボードとマウスで使えるようになった(クリックでフォーカスと前面、Alt+Tab、Mod+Q、選択の受け渡し)。統合で A8 → A2(設定のバインドと xkb)、D10 → A8(`config reload`)、D7 → A8(`[[startup]]`)をつないだ。

計画と違えたこと、後の項目が知っておくこと:
- **A2**: ポインタの下は窓が変わるたびに見直す(`refresh_pointer`。死んだ surface を持ち続けないため)。フォーカスの変化ごとに xdg の `activated` の configure。Place / Raise / Lower / 隠す / 最小化は commit を待たずに描き直す。`KeyboardReset` の足りない押下は普通の経路で押す(バインドが動きうる。wlroots の Wayland バックエンドと同じ)。`ModifiersReleased` は修飾がすべて離れるたびに送る。保留はアプリ内のポリシーでは起きず、W2 が `release_held` と期限での起床をつなぐ。VK のキー(I4)、相対の動き(B5)、TTY の入力(B5)はまだ。**バインドの `Spawn` はまだ記録だけ**(D7 の起動につなぐのは次の波)。
- **A8 + A12**: `mod` は付録 B のとおり `[bindings]` にある。既定の値は付録 B の例(ユーザーの jp、400 ms / 40 Hz)ではなく xkbcommon と `RepeatInfo` の既定。設定のバインドは既定と混ぜる(同じキーは置き換え、`"none"` で消す)。lock は `spawn swaylock`。Alt の拒否リストはネストでホストが shortcuts を渡せないときに設定のバインドだけにかける。serde の derive を使わず表を項目ごとに読む(誤りを全部出すため)。キーボードの設定は変わったときだけ当てる(同じ keymap の送り直しはこの Smithay では起きないが、`repeat_info` と xkb の状態の作り直しが全クライアントに届く)。
- **B2 + O2a**: `repack` は `Result` を返し、出力 0 の原点を保つ(大きくなると負の座標がありうる)。`ScaleSelector::update` は矩形をとる。最初の `outputs.toml` は kanshi と WF からでなく、動いている `DesiredOutputs` から書く(3 の 23 から外れる。手で作る下書きは 7.7)。識別の make は PNP の 3 文字。`outputs.toml` に `enabled` と `transform` を足した。EDID の 3 枚はシリアルを伏せて `crates/kokewm-core/tests/fixtures/edid/` に置いた。
- **O1**: `OutputConfigurator` は短命の `TtyConfigurator`(チェーンは持たず `release` / `adopt` で渡す)。暗黙の修飾子での再試行は断られた head だけ。**各 head の TEST_ONLY は自分の CRTC しか見ないので、帯域や PLL の拒否は最初のフレームの modeset で初めて出うる**: B4 は head ごとに最初のフレームを commit してから次を作り、その拒否もロールバックに含める。Vulkan のレンダラは `DRM_FORMAT_MOD_INVALID` を出さないかもしれず、そのときは暗黙の再試行がすぐ失敗する(S5a か B4 で確かめる)。
- **D7**: 諦めの規則は 0.5 / 1 / 2 / 4 s の後、20 秒に 5 回目で諦める。Supervisor は `State` でなく `Runtime` の `Services` に置き、モジュールは `app::launch`(計画の `app::spawn`)。`Eager` は失敗のときだけ再起動し、終了コード 0 は再起動しない。`[[startup]]` は `WAYLAND_DISPLAY` でつなぐ(ラッパーが 2 つのクライアントを起こすと `WAYLAND_SOCKET` を共有してしまうため)。SIGKILL への格上げはまだない。
- **D10**: `koke-ipc` に型つきの返事(Version、Census、Outputs)とソケットの場所の解き方(`address`)を置いた。子に `KOKEWM_SOCKET` は渡さない(`XDG_RUNTIME_DIR` と `WAYLAND_DISPLAY` から見つかる)。IPC の準備の失敗は起動の失敗(終了コード 1)。古いソケットは引き継ぎ、生きたものがあれば起動しない。出力のスケール / 電源 / HDR と `ime` / `policy restart` は `unsupported`(O3、O5、O8、I5、W2)。

### 15.3 波 2c(2026-10-04): A4、A5、A6、A13、A7、A10、A11。段階 1 の項目がそろった

移動とリサイズ(Mod+ドラッグ、xdg の要求、SSD の帯と縁)、最大化と最小化、popup とその grab、カーソル、1 出力の fractional-scale、SSD、DnD、バインドとポリシーの `Spawn`、headless sway の仮想の装置での e2e(打つ、クリック、Mod+Q、終了、Mod+ドラッグ、メニュー、SSD の帯、遅れて来る装置、2 回の leave)。

計画と違えたこと、後の項目が知っておくこと:
- **A4**: **Mod+左 / 右ドラッグはポリシーの `BindingDecl` でなく kokeWM のポインタのバインド**(契約はキーだけ。設定の表の Mod を使い、ポリシーは `InteractiveStarted` で知る。付録 A はポリシーの行に置いている)。`wm::txn` の束は互いを待たず、始めた順に終わる。最大化と fullscreen の窓は移動もリサイズもしない(WF のドラッグで最大化を解く動きはない)(2026-10-07 に 3 の 17 で変えた: 最大化の窓は移動で最大化を出る、上の縁で落とすと最大化。15.11)。`CancelInteractive` は戻さずその場で止める。ドラッグの間ポリシーに伝えるのは終わりの 1 回。FloatingPolicy に付録 A の Mod+Up / Mod+Down / Alt+Mod+F を足した(Mod が Alt のとき Alt+Mod+F は断られる)。
- **A5**: popup を置く出力は positioner のアンカーの点を含む出力。grab は窓がフォーカスを持つときだけ受け、フォーカスを失うか見えなくなっても終わる(sway と同じ)。popup の出力の enter / leave は自前の重なりで出す(A0 の疑ったずれは本物だった)。窓の移動で reactive な popup を置き直す。census に `app.popups`。
- **A6**: `[cursor]` の項目は `Option`(なければ環境の `XCURSOR_*`)。テーマの代わりは既定の形、次に組み込みの矢印。cursor-shape は v2。アニメのカーソルは最初の絵だけ。カーソルはシーンのスナップショットに入れず、バックエンドが `scene_cursor(output)` で足す。起動済みのサービスは起動時の `XCURSOR_*` のまま。census に `cursor.images`。
- **A13**: `app::preferred_scale` が規則と handler を持つ。窓は最初の出力のスケールを告げられる(2 出力の fixture で 1.0 の出力の窓にも 1.5。面ごとの選択は B3 が `window_scale_frame` を置き換える)。再送は `show_on_outputs` の終わりから。
- **A7**: 決めるのは クライアントの希望 → ポリシーの `ManageReply.decoration` → 設定の `[decoration] preferred` の順で、FloatingPolicy はいつも Client を答える(決めること 5)ので、`preferred = "server"` はポリシーが答えないときだけ効く。装飾は窓の surface の後ろに描く(3 の 16 の popup → 装飾 → surface とは、geometry の外に描く surface でだけ違う)。縁 4、帯 24(論理 px、スケールによらない)、ボタン 16、色は U3 で聞く。fullscreen の窓は装飾なし、最大化の窓は装飾あり。wm の矩形は枠で、クライアントには枠から装飾を引いた大きさを頼む。
- **A10**: 注入の crate(wayland-protocols-wlr / -misc)は kokewm-core の `testkit` の feature の optional な依存。注入の keymap は us(6.4 の jp でなく。kokeWM はホストの keymap を捨てる)。装置は入力の要る試験だけが作る。**終了のバインドはまだ 1 回で終わる**(2 秒に 2 回は B5)。sway の 2 回の leave は kokeWM の後から来た装置でだけ起きる。バインドで起こしたプログラムは監督しないが、終了で SIGTERM を送る。
- **A11**: ドラッグのアイコンはカーソルの層の中、カーソルの下。DnD の Escape での取り消しはない(クライアントが source を消して取り消す)。落としてもキーボードのフォーカスは変えない(S5 の後に変えた: クライアントが受けた drop は落ちた所の窓にフォーカスを与える。15.9)。census に `app.drags`。
- **統合で直したこと**: IPC の閉じる接続を shutdown する(別の試験が fork した子が socket の写しを持つ間、EOF が届かずに落ちていた)。implicit_sync の試験は `fixture.disconnect` で待つ。

### 15.4 波 3(2026-10-04): CP-M2-1、B1、B5、W2、D2 + D6、D3 + D4、D5、U3 の準備

**CP-M2-1**(実装を先にする進め方での軽いレビュー。1 人が 3 つの観点をまとめて見て、試験を先に書いて直した):
- 直した: F1 クライアントのカーソルの hotspot で引き算があふれて panic(debug ビルドのセッションが落ちる)。F2 Failover が C# の遅れたバインドの答えを FloatingPolicy の巡回(callback 1–3)として実行した(W2 の宛先の振り分けと合わせて試験を残した)。F3 ドラッグ中に最大化した窓がポインタに付いて出力からはみ出した。F4 null バッファで unmap した窓が装飾と最大化を失って戻った。
- 直していない: N2 保留の間に押した修飾は緊急の組の判定に入らない(保留は最大 50 ms)。N3 `start_drag` は他のクライアントの press の serial で implicit grab を奪える(M3 の security-context の範囲)。N4 2 出力でカーソルの surface が前の出力から leave しない(B3)。N5 `BindingDecl` に旗がない(ポリシーのバインドは繰り返しも lock 中も効かない)、断った宣言をポリシーに返さない(W4)。
- N1(リモートの World が古くなる)は W2 が閉じた(下)。

計画と違えたこと、後の項目が知っておくこと:
- **B1**: 主出力は窓ごと(`WindowRecord.output` の `ScaleSelector`、ヒステリシスつき)で、popup を含む窓の surface が共有する。カーソルとドラッグのアイコンはポインタの出力。ネストは callback を間引かない(ホストの速さが分からないため)。**TTY の pause の間も callback を約 1 Hz で答える**(M1 からの変更)。fullscreen は `set_fullscreen` で名指した出力、最大化は窓の出力。消えた出力の窓は B1 で残りの出力へ移して `home` を記録する(デバウンスは O4)。damage は出力に共通。
- **B5**: 2 回押しの終了は `input::exit::ExitConfirm`。lock で 1 回目を忘れる。押したキーは pause でも activate でも離す(ボタンは離さない)。`[input.touchpad]` を足した(付録 B にない)。libinput の起動や再開の失敗はセッションの終わり。`--exit-after` は TTY で任意。**本物の libinput の道は S5a で初めて走る**。キーボードの LED はまだ。
- **W2**: リモートのホストは 3 回の期限切れ、答えのない ping 3 回、4 MiB の未読、プロトコル違反、5 秒の Hello なしで**切る**(socketpair のホストは再接続できないので、Unresponsive のままつなぎ続けない)。Supervisor が戻し直す。**World は、変わったときに要求や事象の前に全状態を送る**(差分も新しいメッセージもなし。C# のホストは変えずに済んだ)。`InProcess` をやめ `Failover<Remote, FloatingPolicy>`。バインドの callback は宣言したポリシーへ振り分ける(`Addressee`)。ホストは fd 3 を `KOKE_POLICY_FD` で受け、Wayland は `WAYLAND_DISPLAY` で。Mod+Ctrl+Shift+P の手での切り替えも入れた。`kokectl policy restart` はまだ(O3)。
- **D2 + D6**: primary selection は起動時の設定で決まり、再読込では変えない。focus-steal の防ぎ(30 秒、打っている間)は kokeWM の側で activation の前に見る(契約は変えない)。トークンは期限まで何度でも使える。lock の間の activation は解除まで遅らせる。新しく map した窓のフォーカスの防ぎはまだ。
- **D3 + D4**: `locked` の前にクライアントが lock を消してもロックしたまま、死んだ lock クライアントの覆いは暗い赤(理由が見えるように)。lock 中のキーボードは出力の順で最初の lock surface。ポリシーには lock の要求のときに `Session(Locked)`。出力が点いているかは `State::set_output_lit` だけが変える(B4、O5 が呼ぶ)。idle-inhibit は Smithay のまま。e2e の nested_lock はまだ。
- **D5**: 新しい `InputEvent::PointerRelative`(ネストのホストの相対の動き。二重に動かさないため)。制約は、ポインタのフォーカスの surface がキーボードの持ち主のときだけ効き、動きで有効になる。inhibitor はすぐ認める。解除のときの hint への warp はしない。ネストはホストのポインタを lock しない(11 章)。
- **U3 の準備**: `scripts/nested-run.sh --interactive`。セッションの `config.toml`(jp、400 ms / 40 Hz、`mod = "auto"`、付録 A の設定の行、`[ime]` と `[xwayland]` は切)と `[[startup]]` で foot、gtk4-demo、firefox(使い捨てのプロファイルと試験のページ)、thunar。40 分で終わる。
- **統合で直したこと**: 古い IPC のソケットの試験が、別の試験の起こした子(fork から exec の間に fd を持つ)のせいで生きた listener を見ていた。試験のソケットを listen しないまま閉じたものにした。ポリシーのホストの試験で、偽のホストが報告を書く前に Hello を送っていた競合を直した。

### 15.5 波 4(2026-10-05): B3、B4、B6、B7、D1、F2 + F3、I2、I3、I4、D8 + D9。段階 2 と 3 の項目がそろった

TTY は N 出力で動く(EDID の識別、`outputs.toml`、起動の modeset の順、出力ごとの色と時計)。layer-shell(swaybg の e2e)、presentation-time、fifo-v1 と commit-timing-v1、text-input-v3 と input-method-v2 のシェル、自前の VK と判定の試験 (a)(b)(c)(L2、偽の IM)、satellite を通した Xwayland(xterm と xdpyinfo の e2e、表示番号 90 以上)、子の環境と import(既定は切)。`tty-run.sh` に S5a と S5 のシナリオ。

計画と違えたこと、後の項目が知っておくこと:
- **B3**: カーソルはそれが触れるすべての出力に描く(境目で切れない)。カーソルとドラッグのアイコンの enter / leave とスケールは、描くときでなく事象のときに決める。移動の間もリサイズの間も変わりうる(移動は S5 の後、2026-10-07 から。3 の 17)。
- **B4**: `--connector` はその head だけを動かすセッションの上書き、`--tty-scale` は全 head の上書き、`--tty-hdr on` は HDR を出せる head 全部。最初の `outputs.toml` はコマンドラインの上書きを入れずに書く。起動で断られた head は off のままで、activate のたびにやり直す。HDR の上限は定数 60.5 Hz(設定にするのは O8)。census は `tty.outputs`。stats は 1 つのファイルで行の頭に `output=`。head が去ると `wl_output` の global をすぐ消す(5 秒の遅延は O4)。
- **B6**: ゴールデンは画像でなく、手で計算した物理の矩形の表と、クライアントのバッファの texel の位置。スケールの違う境目では幾何だけを見る。transform 90 も入れた。
- **B7**: セッションの設定は `target/tty-sessions/<日時>-<s5a|s5>/config/`。DP-2 の 60 / 144 Hz を切り替えるため、実行ごとに `outputs.toml` を書き直す(connector で合わせる。EDID の識別は `--tty-check` の表示を目で見る)。前の検査は firefox、thunderbird、chromium、Electron のアプリが動いていれば断る(使い捨てのプロファイルかどうかによらない)。`--check-config` は `outputs.toml` も読む。
- **D1**: Smithay の `LayerMap` の丸めは koke-geom と必ずしも合わない(368/120 で x.5 の幅が切り捨てになる)。使える領域を kokeWM の論理の矩形にクランプするので、右か下で 1 論理 px 足りないことがある。layer の popup は使える領域でなく出力の全体に制約する。3 の 16 の Fullscreen の層を最小の形で足した(前にある fullscreen の窓だけが top の層の上)。`focus::effective` の引数は 5 つ(on_demand の layer と popup の grab)。
- **F2 + F3**: fifo の barrier は再描画で掴み、その出力の次のフレーム(TTY はフリップの vblank、ネストはホストの frame done)で離す。commit-timing の目標は次のフリップ。何も変えない再描画は、その出力が歩調をとる surface の feedback を discarded にする。ネストでホストの presentation がなければ commit の時刻、refresh は不明。
- **I2 + I3 + I4**: IM が死んだときの合成の release はどこにも送らない(grab は IM とともに消える。3 の 2 どおり。X3 の sway とは違う)。grab の keymap は kokeWM が別にコンパイルする(Smithay の keymap ファイルは crate の中だけで、`Xkb::keymap` は unsafe のため)。VK の press は、router が seat の press を取っていれば `Forward`、seat が押していなければ `Source`、クライアントが既に受けていれば捨てる。VK が消えたときの release は今のフォーカスへ(Smithay は後のフォーカスに enter の keys で押下を渡しているので必ず対になる。14.4 の「leave の後は捨てる」とは違うが、(b) を守るため)。VK の修飾は無視し、クライアントには seat の修飾を送る。**本物の fcitx5 での e2e はまだ**(I7)。
- **D8 + D9**: `XwaylandBridge` の trait は作らず、`app::services` のソケットでの起動にした。satellite 0.8.x は `WAYLAND_SOCKET` を Xwayland に渡してしまうので、satellite は `WAYLAND_DISPLAY` でつなぐ(去るのを追えない)。試験の表示の範囲は `--x-displays N-M` と `--x-socket-dir DIR` で渡す。ポータルの見本は `data/kokewm-portals.conf`(xdg-desktop-portal は名前を小文字で探す)。
- **統合で**: 2026-10-05 の朝のシステムの更新(vulkan-validation-layers 1.4.363、mesa 26.2.4、xwayland-satellite 0.8.3、fcitx5 5.1.23 など)で、validation の設定 `syncval_submit_time_validation` が非推奨の警告を出すようになり、validation の門で GPU テストが落ちた。後継の `syncval_full_validation` にした。X3 と I4 の偽の IM は fcitx5 5.1.22 の振る舞いに合わせてある(5.1.23 は I7 か S6b で確かめる)。e2e の 2 つの既知の揺れ(weston-simple-dmabuf-feedback の「窓が出ない」(09-29 から)と、負荷の下のネストのペーシング)は単独では通る。

### 15.6 波 5(2026-10-05): CP-M2-2/3、O2b、O3、O8、O4、O5、O6、O7、F4、W4、W5、W6、I5、I6、I7、I8

**CP-M2-2/3**(軽いレビュー、1 人で 4 つの観点): 直した 3 件。IME の popup で text-input のカーソルの矩形が i32 であふれて panic(どのクライアントでも送れる)。ロック中に出力が消えるとキーボードが消えた lock surface に残り、解除できなかった。S5 の swaylock のバインドに `when_locked` がなく、lock クライアントが死ぬとロックを取り直せなかった(U3 の設定も同じに)。

計画と違えたこと、後の項目が知っておくこと:
- **O2b**: `--save` は `outputs.toml` を解析したものから書き直す(項目は保つが、ユーザーのコメントは消える)。窓は出力の角の動きに付いて行き、縮んだ出力や出力の外ならクランプする(ネストの `follow_host` でも)。実行中の変更は KMS に断られた head をやり直さない(activate と hotplug の落ち着きはやり直す)。
- **O3**: IPC の行動は State に積まず、IPC の calloop の源から `IpcTarget` で直接ループのデータを呼んですぐ答える(3 の 20 から外れる)。スケールは 120 分の 1 で表せない値を断る。`policy restart` と `ime restart` は再起動を始めたところで答える。
- **O8**: HDR の上限は `config.toml` の `[outputs] hdr_max_refresh_hz`。デバッグの旗の整理は狭く、`--debug-cursor` と `--tty-sdr-white` だけを消した(S3 / S4 のシナリオと M1b の GPU の門がまだ使う旗は残した。一覧は architecture.md)。`kokectl outputs` の返事に HDR の欄がまだない。
- **O4**: hotplug は 2.5 秒(来る、変わる)と 5 秒(去る)で落ち着く。落ち着くたびに `outputs.toml` を読み直し、つながっている head を全部 O2b の配置でやり直す(隙間も重なりもない)。activate でも走査し直す。出力がすべて消えたときの窓の置き場はあるが、点いていないだけの出力の窓は動かさない。census の `app.output_globals` は TTY の head だけが数え、pause をまたいで同じ。
- **O5**: DPMS はフリップを捨てない(待っているフレームを見せてから CRTC を消す)。電源の段は色の段の前、消えている head への色は理由つきで断る。`disable_on_fullscreen` は DPMS の見張りだけを止める(ext-idle-notify は止めない)。DPMS の見張りは idle-inhibitor に従う。
- **O6**: 起床の確かめは link-status、CRTC の ACTIVE とモード、`reset_state` と全面のフレーム、色の書き直し。connector の走査し直しは O4 の道。読み返しは 3 refresh 後、やり直しは 250 ms から倍で 5 回まで。`abandon_flip` は `Result`。古いフリップの事象を捨てる守りを足した。
- **O7**: VT、DPMS、起床の 100 回は L3(GPU の試験)。census は VT の往復と同じキーで比べる。resume の遅延は試験の要約の行(製品の stats ではない)。
- **F4**: 試験は DRM の timeline の syncobj が要るので GPU の試験で走る。global はレンダラ自身の render node が `supports_syncobj_eventfd` を通るときだけ出す。ネストでも出す。**Smithay 928d4a9 はクライアントが消した timeline の syncobj のハンドルを kokeWM が終わるまで消さない**(Mesa はリサイズでスワップチェーンを作り直すので、長いセッションでカーネルの中に溜まる。census には見えない)。Smithay に Drop を足すか自前の実装か、U4 の前にユーザーに決めてもらう。→ **決めた(2026-10-05): Drop を足す**。第 6 波で `third_party/smithay` に vendored した 928d4a9 に kokeWM の patch(timeline の Drop と、同じバッファを新しい点で commit し直したときの release の点)を当てた(15.7)。
- **W4 + W5 + W6**: SDK の窓の規則は述語(`Func<NewWindow, bool>`)で、Manage のときだけ当てる。命令は差分だけを送る。適合の試験は両方の実装が同じ JSON のベクタ(`proto/kokewm/policy/v1/conformance/`)を読む。C# の既定のポリシーの Alt+Tab は見えている workspace の窓だけを巡回する(FloatingPolicy は 3 の 12 のまま隠れた窓も)。activation は窓の workspace に切り替える(そのため host に `TakeCommands` を足した)。C# のホストを再起動すると workspace の並びは失われる。
- **I5 + I6 + I7 + I8**: fcitx5 の持ち主の検査は `busctl` でなくバスの `NameHasOwner` と `GetConnectionUnixProcessID`(サービスの起動を誘わない)で、起動のたびに見る。断られた起動は失敗に数えない。子の環境に `XDG_DATA_HOME`、`XDG_CACHE_HOME`、`XDG_STATE_HOME` を足した(fcitx5 の辞書と学習のため)。IME の popup は overlay の層の上(3 の 16 は下)、ポインタを受ける。**本物の fcitx5-skk(5.1.23)の e2e が通った**(`Nihongo` → `日本語`、IME 中のメニュー、`kokectl ime restart` の後、1000 × 10 キーの台帳、ログに keysym も keycode も出ない)。5.1.23 は deactivate でリピートを止めるので、押しっぱなしの暴走は再現せず、I8 の赤は線の上の検査(`deactivations_holding_keys`)。
- **統合で**: kokectl の `output … power` は O5 の `set_power` に、`ime restart` は I5 の再起動につないだ。起床の後に connector を走査し直す。DPMS の要求と kokectl の電源は同じ wishes を通る。

### 15.7 波 6(2026-10-05): Smithay の patch、CP-M2-4..7、入力の穴、契約と運用の穴、W7、S6 の手順、U4 の準備

**CP-M2-4..7**(軽いレビュー、1 人で 5 つの観点): 直した 2 件。上限を下げた再読込の後も HDR で示している head が、他のすべての出力の変更(DPMS、電源、スケール、hotplug)を `HdrRefresh` で止めていた(規則は求めた head だけに当てる)。pause の間も DPMS の時間を数え、別の VT から戻ると画面が消えていた(何も点いていない間は数えない)。

計画と違えたこと、後の項目が知っておくこと:
- **Smithay の patch**: ADR-002 の決定 3 の `sim1222/smithay` の枝でなく、`third_party/smithay` に vendored した木と同じ `[patch]` のキー(ネットなし、Cargo.lock はオフラインで解ける)。`check.sh` が `kokewm.patch` と木の一致を見る。合成の subsurface で同じバッファの 2 つの保留の commit の点が先に signal される端は残る(上流の問題、まれ)。
- **入力の穴**: キーボードの LED、pause と activate でのボタンの解放(`InputEvent::PointerReset`)、commit ごとのポインタの更新、HoldQueue の相対の動きの合わせ、**新しい窓のフォーカスの防ぎ**(WF の focus-steal-prevent: 打っている間に map した窓は `ManageReply.focus` でもキーボードを取らず、フォーカスの窓のすぐ後ろ。Ctrl、Alt、Super と押したキーは打つことを終える。xdg-activation も同じ規則で、D6 の Ctrl+N は activation を止めなくなった。波 9 で、フォーカスの窓のダイアログ(親をたどるとフォーカスの窓に着く窓)はこの防ぎから外し、ポリシーのとおりフォーカスを取る。activation も同じ。防いだときは INFO で書く。15.10)、保留の間の緊急の組(保留が終わったときに押されているキーの第 1 レベルの keysym から修飾を出す)。
- **契約と運用の穴**: `BindingDecl.flags`、`BindingsRefused`、窓ごとの不透明な札 `WindowInfo.tag` / `SetTag`(kokeWM は workspace を知らないまま。C# の SDK が workspace を札に書き、ホストの再起動で読み戻す)、Alt+Tab と Alt+Shift+Tab は繰り返す(付録 A に旗はない)、`kokectl outputs` の HDR の欄、SIGTERM の 5 秒後の SIGKILL、`--exit-when-clients-exit` はサービスを数えない。
- **W7**: ホストが決めない間、ホストの callback のバインドは同じキーの FloatingPolicy のバインドに代わる(3.5 の「飲んで何もしない」は FloatingPolicy が結ばないキーだけ。3.12、7.6 の「全窓に届く」のため)。セッションの host は `Koke.Policy.Default.dll`(付録 B の例は `Koke.Policy.Host.dll` を名指していたが、それはライブラリ。2026-10-08 に付録 B を直した)を `env DOTNET_EnableDiagnostics=0 dotnet` で。`check-cs.sh` は `check-gpu.sh` より先に走らせる(e2e が Debug のビルドを使う)。
- **S6 の手順**: s6-vt は自動の 10 回とバインドの 2 回の 2 つの実行(`--tty-vt-roundtrip VT:DUR[:N]`)、s6-suspend はスクリプトが後ろで 10 回、s6-dpms は 60 Hz の HDR で、s6-hdr は 3 つの実行。設定は実行ごとに書く。
- **U4 の準備**: census の行は 15 分ごとと、終了の手順の最初(要求された終わり、致命的なエラー、ホストを失ったとき。落ちたときはない)。RSS と fd も書く。`u4-session.sh` は今の木のビルドでない subject を止めず知らせる。`capped.sh` は `choom -n 1000`。
- **統合で**: S6b の s6-policy と U4 の前の検査は `policy_host_section` で、publish した BUILD が木(U4 は subject)のビルドのホストだけを使う。W7 の e2e は、札で workspace が戻ること、宣言が 1 つも断られないこと、止まったホストが SIGKILL で終わって戻ることも見る。S6 の要約と tty_report は W7 の INFO の行と census の終了の行を読む。

### 15.8 波 7(2026-10-06): CP-M2-8 と残った穴

Codex は 2026-10-05 の夜にまた週の上限に達した(2026-10-11 00:04 まで)。波 6 の前のレビューは Claude の軽いレビュー(CP-M2-8)で代え、main へのマージの前に Claude だけで見たコミットを Codex で見直す。

- **CP-M2-8**: 直した 1 件。S6b の写しの fcitx5-skk の辞書の一覧が、写しの外の絶対パスの辞書を `mode=readwrite` にしていると、ユーザーの元の辞書(別の SKK と共有するものなど)に書きうる。写しの外の書き込み可能な辞書があれば始めない。もう 1 件(timeline を消すと待っている acquire が永久に来ない)は試験が赤になったが、カーネル(`drm_syncobj.c`)を読むと fence のある点は syncobj を離れて fence に付くので起きないと分かり、取り下げた。
- **ユーザーの決定(2026-10-06)**: S6a の suspend の間の sudo のチケット(同じ VT のログインのプロセスが `sudo -n` を使える)は今のままでよい。S6b の fcitx5 の写し(辞書と学習)は実行が終わったら消し、`im-copies.txt` にパスと大きさだけを残す。
- **残った穴を閉じた**: `RollbackFailed` の head を `configure_heads` で必ず off に記録する。隠れた窓への activation は見せてから前に出す。`--save` は双子のモニタに共有のプロファイルに書かず、そのモニタだけの項目を足す。pause の間は hotplug の落ち着きで KMS を触らず、activate でまとめて当てる。fcitx5 の持ち主の検査は 2 つの busctl の問いを合わせて 300 ms まで。C# のホストが落ちている間にモニタが戻っても、タグ(`from=` のモニタの指紋)から workspace を戻す。`start_drag` は implicit grab の surface を持つクライアントからだけ(CP-M2-1 の N3)。
- **残したもの**: Smithay の `merge_into` の同じバッファを 2 回の隅(`third_party/smithay/README.md` に記録)。

### 15.9 S5a と S5 の結果と波 8(2026-10-06 – 07)

ユーザーが 2026-10-06 の 23:40–00:00 JST に VT3 のログインから `scripts/tty-run.sh` で S5a(s5a-check、s5a-60hz、s5a-144hz)と S5(s5-desk 9 分、s5-x、s5-game)を回した。被験体は 44cbabb の debug ビルド(Wayfire は VT2)。証拠は `docs/research/evidence/m2-s5/`。

- **6 つとも**終了コード 0、`gpu=idle census=ok validation_errors=0`。許可リストの外の WARN / ERROR は s5-desk の 9 行(Smithay の ERROR「surface missing from known popups」)だけ。要約の DRM の hotplug は 0。
- **ユーザーのメモ**(s5-desk の `notes.log`): 窓を DP-2(1.5)へ引くと、引いている間はぼやけ、離すとくっきりする(組み直すアプリもある)。dolphin から別の dolphin への drop が効かない(同じ窓の中と chromium へは効いた。thunar は kokewm.pid のパスの誤りを出した)。クリップボードと通知、swaylock、VT の切り替えは動いた。
- **ユーザーの決定(2026-10-07)**: ぼやけは 3 の 17 のとおりの振る舞いだった。「動かしている間も切り替える」。3 の 17 を書き換えた(1.5 の C10、5 の B2、15.5 の B3、architecture-proposal も)。

波 8(4 人の作業者、統合で 1 つに)で見つけて直したこと:
- **VT の往復で出力を作り直していた**(S5a の 2 つと s5-desk): 別の VT のデスクトップがコネクタを probe し直すと、同じモニタのモードの一覧が増える。activate の読み直しで O4 の hotplug がその `Changed` を別のモニタとして扱い、3 つの head を消して作り直した(「census after resume」に `app.output_globals: count 3 -> 6`。s5-desk の 2 回目は 5 秒の linger の中の pause で `6 -> 3`。要約の「heads driven」に各 head が 2 回、modeset が 1 つ多い)。直した: 前と同じモニタ(EDID の識別、HDR のシンク、物理の大きさ。`HeadFacts::shows_same_monitor`)を見せる `Changed` は去りも来もせず、事実に合わせて構成し直すだけ(出力と global は残る。望むモードがもうないときだけ駆動し直す)。別のモニタは前のとおり 1 回で作り直す。3 の 25 にこの規則を足した。S6a の s6-vt の期待(resume ごとに `changes=[]` で 12 回、modeset は 1 + resume)は書いたまま設計どおりに成り立つ。
- **移動の間のスケール**(上の決定): 移動の一歩ごとに(grab の callback が窓を置き、Smithay のポインタの外の `finish_interactive` で。中でやると frame callback の答えから commit の処理がポインタを取り直して止まる)`show_on_outputs` を走らせる。enter / leave は重なりに従って一歩ごと(ほかの配置と同じ)、スケールと frame callback の出力は選んだ出力が変わったときだけ。`ScaleSelector::update` の `moving` はなくした。移動のたびの費用(commit 1 つほど)は 1000 Hz のマウスで測っていない。
- **dolphin の drop**: KIO は落ちた所に Move Here / Copy Here / Link Here のメニュー(grab する popup)を出す。A5 は popup の grab をフォーカスのある窓にしか許さず、A11 の drop はフォーカスを変えなかったので、kokeWM がメニューをすぐ `popup_done` で閉じ、KIO は取り消した(action の交渉は原因でなかった)。**A11 を変えた**: クライアントが受けた drop は落ちた所の窓にフォーカスを与えて前に出す(その所の press と同じ。KWin も drag の先にフォーカスを与える)。受けられなかった drop、取り消し、`release_buttons`(pause、ポインタが出力の外へ)の drop はフォーカスを変えない。A5 と 3 の 3 は変えない。6.4 の nested_dnd は本物の dolphin が受け手、source は試験のクライアント(画面の上のファイルの絵を探さない)の形になった。Qt は最後の press の serial で grab するので、e2e は先に dolphin を 1 回押す。
- **popup の ERROR**: Qt は popup を隠すたびに xdg_popup.destroy、xdg_surface.destroy、wl_surface.attach(nil)、commit を送る。Smithay 928d4a9 の popup の pre-commit の hook はその正しい commit を親のない popup と見て、`known_popups` に見つけられず ERROR を書いていた(commit は通り、害はない)。**Smithay の patch の 3 つ目の項目**: 生きた xdg_popup のない surface では hook がすぐ戻る(MIT、上流に出せる形。15.7 の patch に足す)。2026-10-05 の決定は timeline の Drop の項目だけだったので、ユーザーに確かめ、2026-10-07 に「入れる」と決めてもらった(`third_party/smithay/README.md`)。
- **取りこぼしの解析**(s5-desk、545 秒): 要約の「missed vblanks」は、クライアントが frame callback を待つだけのフリップも数えていた。前のフリップから 1 refresh 以上たって描き始めたもの(クライアントが遅い)と間に合って描き始めたもの(kokeWM の描画と commit か GPU)に分けると、DP-2(144 Hz)の 3196 / 13126 は 2160 が遅れて始まり、1036 が間に合って始まった(610 は次の vblank の後の commit、426 は vblank の約 1 ms 前の commit で GPU が間に合わない)。HDMI-A-2 は 590 のうち 582、DP-4 は 630 のうち 625 が遅れて始まった。s5-game の DP-2 は 148 と 73、s5a-144hz は 8 と 0。DP-2 の描画(描き始めから commit)は p50 0.90、p90 3.13、p99 7.85 ms(4 ms を超えるのは使っていた最初の約 270 秒)。偽の scanout の比べで debug は最適化したビルドより軽いフレームで約 2 倍、ループ自身の CPU で約 7 倍遅い。重い 5–6 ms の DP-2 のフレームは shm の upload(ビルドで変わらない。ADR-014 の後回しの「staging へ直接写す」)。直したこと:
  - **7.0 の凍結する被験体は session のプロファイルのビルド**: `[profile.session]`(release を継ぎ、debug assertions と overflow checks を残し、line tables)を `cargo build --offline --locked --profile session -p kokewm -p kokectl` で `target/tty-subject/session/` へ。debug は被験体にしない。7.7 の U4 は `--build session|release`(debug は断る)。e2e と門は dev のまま。
  - 要約は head ごとに 2 つの数(遅れて始まった取りこぼし、間に合って始まった取りこぼし)を出す(7.3 と 7.5 の「出力ごとの取りこぼし」。tty_report の `flips` は分けない)。
  - `ShmBuffer::copy_rows` は damage より上の行も毎回確保して 0 で埋めていた(4K の下の 20 行で 0.99 ms)。damage の行だけを写す(0.01 ms)。koke-render の `update_texture_rows` と koke-gpu の `stage_upload_rows` を足した(足すだけの API)。
  - 変えなかったもの: wave 6 の commit ごとのポインタの更新と、damage のたびにすべての head が描こうとすること(最適化したビルドでマイクロ秒)。
- **IME の e2e の揺れ**(波 8 の作業者が見つけた。`nested_ime_skk_commits_nihongo_into_foot_and_again_after_a_restart` が単独で 5 回に 2 回、全体の 2 回とも落ちた。foot が空の行を読む): 統合で foot のプロトコルのログを取って調べた。**順は失われていなかった**: kokeWM は IM の確定(commit_string、preedit の消去、done)を、fcitx5 が後から VK で返す Enter より先に foot へ送っていた(L2 の `text_the_input_method_commits_reaches_the_client_before_the_key_it_hands_back_next` で固めた。直す前から緑で、順を逆にすると赤)。落ちたのは、foot が preedit を描くたびにカーソルの矩形を commit し、その commit が kokeWM に着く前に kokeWM が送った `done` の serial(kokeWM が読んだ commit の数。text-input-v3 のとおりで、wlroots と KWin も同じ)が foot の数と合わず、foot がその `done` を確定ごと捨てたため(プロトコルは合わない serial の `done` も当てよと言う)。一度に打つ e2e でだけ開く窓。製品は変えず、e2e は foot が変換(`▼日本語`)に追いつく(`im_wire::text_input_caught_up`: その `done` の後に foot が commit したか、その `done` の serial が古かったか)まで Enter を待つ(人は変換を見てから押す)。統合で nested_ime の 4 つを 10 回回して 10 回とも通った。人の速さでは起きにくいが、S6b で foot に打つときに確定が消えないかを見る。消えるなら、text input の commit の後に表示中の preedit を新しい serial で送り直す手当てを決める。
- **起床の 100 回の L3 の揺れ**(`a_hundred_wakes_leave_the_census_at_its_baseline` が負荷の下で「a frame is queued: not within 10s」): 起床の読み直しは駆動の 3 refresh 後の時計で、全面のフレームのフリップを待たない。負荷で GPU が遅いとフリップが残ったまま head が戻り、試験の `pend_a_flip` が自動のフリップを止めたので、次のフレームが永久に並ばなかった(試験の作り。同じ状態を作った一時の試験で同じ文で赤、直して緑)。`pend_a_flip` は残ったフリップを先に済ませてから止める。

S6a で実機で確かめること(被験体は session のビルドで作り直す。最初の全体のビルドは 8 ジョブで約 4–5 分):
- 窓を DP-2 と 1.0 の出力の間で引くと(foot、firefox、chromium)、6 割ほど越えたところで離す前にくっきりし、落としたときに組み直さず、境目で揺れない。
- dolphin から dolphin への drop で KIO のメニューが出て Move / Copy が効き、落ちた先の窓がフォーカスを持って前に出る。drop のたびに前に出てよいか、フォーカスだけにするかをユーザーに聞く。dolphin のツールチップとメニューで「surface missing from known popups」が出ない。
- VT の往復で、resume ごとに `census after resume changes=[]`、各 head が「heads driven」に 1 回、modeset は 1 + resume、INFO「the head's connector reports other facts of the same monitor」(「head connected with another monitor」でない)。
- DP-2 の描画の p50 が 0.4–0.5 ms 前後、「間に合って始まった」取りこぼしが S5 の 1036 / 545 秒より大きく減る(残るのは thunar や 4K の foot の大きな shm の描き直し)。「遅れて始まった」ものはクライアントのもので変わらない。

- **ユーザーの決定(2026-10-07、波 8 の後)**: Smithay の patch の 3 つ目の項目(popup の pre-commit の hook)は入れる。foot が serial の合わない `done` を捨てる件は、S6b で人の速さで確定が消えるかを見てから決める(消えるなら、クライアントの commit ごとに今の preedit を新しい serial で送り直す回避を入れる)。S5 の証拠に入力の装置の名前(Varmilo、Logitech など)が入ることは、そのままでよい。

### 15.10 S6a と S6b の結果と波 9(2026-10-07)

ユーザーが 2026-10-07 の 06:41–07:36 JST に VT のログインから `scripts/tty-run.sh` で S6a(s6-vt-auto、s6-vt-bind、s6-suspend、s6-dpms、s6-hotplug、s6-scale、s6-hdr-144、s6-hdr-on、s6-hdr-restart、s6-media)と S6b(s6-ime、s6-policy)の 12 の実行を回した。被験体は bb9ee94 の session のビルド(`target/tty-subject/session/`、ビルドの ID `bb9ee940ae74-e3b0c44298fc-e3b0c44298fc`)。証拠は `docs/research/evidence/m2-s6/`。

- **12 のうち 11 が**終了コード 0、`gpu=idle census=ok validation_errors=0`。s6-media だけが終了コード 3(終了の census の検査が `surfaces 0 -> 1`、`gpu.image.imported_dmabuf 0 -> 2`、`vk_smithay.dmabuf_cache 0 -> 2` で落ちた。下)。許可リストの外の WARN / ERROR は s6-suspend の 10 行と s6-hotplug の 3 行(どちらも WARN「flip pending for 1s」)と s6-media の census の ERROR だけ。
- 設計どおりだったもの: s6-vt は自動の 10 回とバインドの 2 回で `census after resume changes=[]` が 12 回、modeset は 1 + resume。s6-suspend は起床 10 回で head が 30 / 30 戻り、捨てたフリップは 0。s6-dpms は 40 回の切りと入れ(kokectl の 40 個がどれも 0 で終わった)。s6-scale は kokectl の出力の変更 27。s6-hdr は 144 Hz の `hdr on` が理由つきで断られ、60 Hz の `hdr on --save` で XR30、起動し直すと HDR で始まり `hdr off --save` で SDR に戻った。s6-policy は C# のホストを pid ファイルで 6 回 SIGKILL し、そのたびに FloatingPolicy が代わって 0.5–1 秒後にホストが戻り(宣言 15、断り 0)、`kokectl policy restart` も 1 回通った。
- **ユーザーの報告**: 1) DP-4 の電源ボタンでは窓が動かず、動いたのはケーブルを抜いた 1 回だけ。ケーブルの抜き差しは端子が傷むので 1 回にしたい。2) AV アンプ(HDMI-A-2)の電源を入り切りすると、窓が一瞬ほかのモニタへ移った。3) 動画(mpv)は DP-2 とそれ以外で再生の速さとフレームレートが違い、60 Hz の出力にいるか半分以上かかるとコマが落ちる。4) 窓の大部分が境目を越えてから描き直される(スケールが変わる)のは問題ない(波 8 の「動かしている間も切り替える」の確かめ)。5) dolphin の Shift+Del の確認のダイアログが dolphin の後ろに、キーボードなしで出た。6) C# のポリシーは kill しても戻った。

波 9(4 人の作業者、統合で 1 つに)で見つけて直したこと:
- **AV アンプで窓が移った**(報告 2): 2 回の入り切りで 4 回の切断があり、長さは 2.06、2.13、2.06、2.20 秒(5 秒の落ち着きの内)。戻ったコネクタは EDID の識別、HDR のシンク、モード(41 個)が同じで、物理の大きさだけが 0x0 と 530x300 を交互に述べた。`HeadFacts::shows_same_monitor` は大きさをそのまま比べたので、戻るたびに「head connected with another monitor」とし、2.5 秒後に出力を消して作り直した(output=4..7。要約の「monitors gone: 5, come: 5」のうち 4)。窓は 5 秒の切断の落ち着きでなく「別のモニタ」の道で動いた。**直した**: 大きさは両方の読みが述べるときだけ比べる(EDID の 0 は「述べない」)。述べた大きさ、識別、HDR のシンクが違えば前のとおり作り直し、5 秒を超える抜去も前のとおり窓を動かす(3 の 25)。L0 の `a_connector_that_states_no_size_shows_the_same_monitor`、L3 の `a_monitor_back_from_a_flap_without_its_size_keeps_its_output`。
- **DP-4 の電源ボタン**(報告 1): カーネルは CONNECTOR=548 の uevent を、抜く前に約 0.72 秒の間の 4 組送った。組 1 と 3 は 2 回の読みともつながったまま、組 2 と 4 は最初の読みが切断で 0.7 秒後の読みが接続で、束ねは差し引き何も変わらないとみた。BenQ GW2480 は電源ボタンで切ってもシンクとして残るか、1 秒未満だけ切れる。モニタの振る舞いで、5 秒の落ち着きが吸うのは設計どおり。ケーブルを抜いた 1 回は 5 秒後に「head disconnected」、挿して 2.5 秒後に「head connected」で、窓が移って戻った。7.5 の s6-hotplug を、電源ボタン 3 回とアンプ 2 回(窓は動かない)、ケーブルの抜き差し 1 回だけに変えた(`tty-run.sh` の手順と hotplug の窓の文、tty_report の `Exercise::Hotplug { gone: [("DP-4", 1)], kept: ["HDMI-A-2"] }`)。
- **WARN「flip pending for 1s」**(s6-suspend の 10 回、s6-hotplug の 3 回): s6-suspend の 10 回のうち 9 回は、眠る前に並べたフリップを終える FrameDone で `VblankClock` が `catch_up` するときに、freeze と resume の CLOCK_MONOTONIC の時間がすでに 1 秒を超えていたもの(「woke from a suspend」より前)。起床の戻り道がどれも扱った。**直した**: 起床から戻る途中の head か、前の見張りの後に眠った機械では INFO「flip pending across a suspend for 1s」(`WakeDetector::sees_a_wake` が起床を取らずに見る)。要約の起床の行に「flips late across a suspend: N」を足した(3 の 27)。残りの 1 回と s6-hotplug の 3 回は本当の止まりで、コネクタの読みが続けて約 1.5 秒ループを止めた後だった: DRM のマスターの fd で `connector_facts` は HDMI-A-2 がつながっている間 0.676–0.824 秒(抜いている間は 10 ms、pause の間は 0.08 ms)かかり、hotplug、起床、activate(s6-vt-auto で 0.673 秒)、起動の読みのすべてがそうだった。drm-rs の `get_connector(handle, false)` も、mode のないコネクタには `count_modes = 0` で GETCONNECTOR を聞き、マスターではカーネルがそれを強制で probe する(`drm_connector.c`)ので、読むたびに DP-1、HDMI-A-1、DP-3、HDMI-A-3 を probe していた。**直した**: `backend::tty::card::ConnectorReading` が drm-ffi で mode 1 つ分の場所を渡して読み、probe しない。probe するのは mode を挙げず、カーネルが切断と言わないコネクタだけ(3 の 25 の例外)。ioctl そのものは試験で走らない(`/dev/dri` に触らない)。読みの時間は次の実機で確かめる。
- **mpv の速さとコマ落ち**(報告 3、s6-media): 60 Hz の出力は飢えていなかった。DP-4 は mpv がいた 59–198 秒に毎 vblank 変わったフレームを出し(毎秒 60、飛ばし 0、8093 フレーム)、描き始めは vblank から 0.5 ms 内、時刻は 16.667 ms ± 7 µs。B1(`callback_due`)、F3(fifo と commit-timing のバリア)、F2(presentation feedback)、1 つのループの再描画の順はどれも正しかった。mpv の `stdout.log` の `DS: 比/delayed` では、V 65–173 秒(比 1.0)に delayed が 118 から 433 へ(毎秒約 2.9)、窓を出力の間で動かした間(V 7–64 秒と 174–179 秒)は比が 1.0 と 2.4 を行き来して 1.0 の間は同じく毎秒 2.5–3、後の DP-2 では V 180–584 秒に 448 から 503(毎秒約 0.13)。V は 600 秒の実時間で 584 秒にしか進まなかった。mpv 0.41 は最後に `wl_surface.enter` した出力の refresh を表示の速さにし(Mesa 26.2 の FIFO と wp_presentation v2 のとき mpv は自分の vsync を切る)、kokeWM は境目の窓を `ScaleSelector`(1.5 倍のヒステリシス)の出力で歩調をとるのに、出力への enter は窓が動いた順だった。本物の mpv を 144 Hz と 60 Hz の偽の 2 head の TTY のループで回した一時の計りで、歩調が 144 Hz で mpv の思う出力が 60 Hz のとき 8 秒に delayed +64–69 で 2.4 倍速、逆のとき +27–28 で 0.5 倍速(mpv の見積もりが勝つまで約 25 秒)、2 つが合っていれば 0–2。**直した**: 窓の surface が最後に enter する出力は窓の出力(新しい純粋な `app::windows::enter_order`。3 の 17、3 の 32)。同じ計りで 9 つの局面すべてが 8 秒に +0–2、mpv の比は歩調の出力の比(60 Hz で 1.0、144 Hz で 2.4)、動画は 8 秒に 8 秒進んだ。L2 の `the_windows_output_is_the_one_its_surface_entered_last` と `a_fifo_client_gets_one_update_a_frame_of_its_output_and_its_refresh`(後者は直す前から緑の特性の試験)。比 1.0 で一様に毎秒約 3 の delayed が 110 秒続いたこと(ほぼ 1 倍速)は計りで再現しなかった。窓が 1 つの出力に収まっていて y が上がり続けるなら、mpv を `--msg-time --msg-level=vo=v,vo/gpu-next/wayland=v --dump-stats=<target/ の下>` で回して残す。DP-2(144 Hz)の 60 fps は比 2.4 で 2 と 3 の refresh を交互に見せる揺れが残る(VRR は M2 の外)。
- **s6-media の終了コード 3**: `app::idle` が inhibitor の surface を強い `WlSurface` で持っていた。Smithay は inhibitor がクライアントと一緒に去っても `uninhibit` を呼ばず、死んだものは次のループの反復の `follow_idle` でしか落ちない。終了はクライアントを閉じて 1 回 dispatch するだけで反復を回さずに census を見るので、mpv の surface と、それが持つ fifo のバリアで止まった 2 つの commit(1080p の dmabuf 2 つ)が残った。inhibitor を持つ S6 のクライアントは mpv だけで、ほかの実行は通った。**直した**: 列は `Weak<WlSurface>` を持つ(L2 の `an_inhibitors_surface_goes_with_its_client` と `the_inhibitor_of_a_client_that_went_keeps_nothing_of_it`、L3 の `an_inhibitor_and_held_commits_at_exit_pass_the_census_check` と head が消えているときの同じ試験)。統合で、同じ漏れを surface の破棄の hook(`forget_inhibitors_of`)で直した別の作業者の版は捨て、試験は両方残した。
- **mpv が kokeWM の終了の後も終わらなかった**(`cleanup.txt` で mpv の組に TERM、次に KILL): mpv は終了の手順の最初の SIGTERM を受けて「Exiting... (Quit)」としたが、vo のスレッドが空きのスワップチェーンの画像を `DRM_IOCTL_SYNCOBJ_TIMELINE_WAIT` で待ったままだった。Smithay 928d4a9 は blocker(fifo のバリア、commit timer、acquire point)が止めている commit を surface の破棄でキューごと落とし、destruction hook は pending と current の release point しか signal しないので、その commit の点は誰も signal しなかった。**直した**: Smithay の patch の 4 つ目の項目で、`DrmSyncobjCachedState` は持ったままの release point を drop で signal する(`merge_into` と hook は signal する点を取り出すので 2 度 signal しない。3 の 33)。L3 の `a_held_commit_is_released_when_its_client_goes`。一時の e2e の計り(headless sway の中の mpv)で、直す前は終了コード 3 と mpv の待ち、inhibitor の直しだけでは census は通るが mpv は待ったまま、両方で mpv はすぐ終わった。
- **dolphin のダイアログ**(報告 5、s6-ime): 波 6 の新しい窓のフォーカスの防ぎ(15.7)が親を見ていなかった。Shift は打つことを終えない(終えるのは Ctrl、Alt、Super)ので Del は打鍵で、KIO の削除の確認(`set_parent` で dolphin を親にする QDialog)は `TYPING_QUIET`(1 秒)の内に map し、`app::activation::focus_new_window` がフォーカスを渡さずにフォーカスの窓のすぐ後ろに置いた。`wm::Stack` にも親の規則がなかった。kokewm.log には何もない(その行は DEBUG だった)。L2 で再現した。**直した**: 親をたどるとフォーカスの窓に着く窓(`Windows::is_dialog_of`。親の輪で止まらないよう上限つき)は防ぎから外し、ポリシー(`ManageReply.focus`)のとおりフォーカスを取る。xdg-activation の `Typing` も同じ述語。防いだときは INFO「a window maps without the focus: the user types」(窓の ID だけ)。`wm::Stack` は家族(窓、そのダイアログ、その先のダイアログ)を一続きに、親をいちばん後ろに保つ: 順の変化はどれも `regroup` で終わり、家族はいちばん前の者の所へ、raise は家族ごと、lower はダイアログを親のすぐ前で止める(`verify_invariants` が `Stack::is_grouped` を見るので、親と輪を含む既存の proptest がこの規則も覆う)。窓が後から親を持つと `parent_changed` が描き直しを求める。C# の SDK の `Changes.Raise` / `Lower` も同じ規則(内部の `Stacking`)で、重なりが変わらなければ何も送らない(4.3)。打っている窓と別の窓のダイアログは前のとおりフォーカスを取らず、フォーカスの窓のすぐ後ろに親と一緒に置く。
- 変えなかったもの: DP-4 の電源ボタンの振る舞い(モニタのもの)。foot が serial の合わない `done` を捨てる件(15.9)は S6b の報告に挙がらず、回避は入れていない。

- **ユーザーの決定(2026-10-07)**: Smithay の patch の 4 つ目の項目(落ちた commit の release point の signal)は**入れる**(`third_party/smithay/README.md`)。

U4 か短い再実行で確かめること(被験体はこの木から session のビルドで作り直す):
- **s6-hotplug**: 電源ボタン 3 回とアンプ 2 回で窓が動かず、アンプは INFO「the head's connector reports other facts of the same monitor connector=HDMI-A-2」(「head connected with another monitor」でない)、ケーブルの 1 回で「monitors gone: 1, come: 1」。「Device changed」からコネクタの行までが約 1 ms(約 0.67 秒でない)、読みの後に WARN「flip pending for 1s」も calloop の「event for non-existent source」もない。電源ボタンを押したときにまだ DP-4 のフリップが遅れるなら、リンクの問題を疑う(古いログはループが止まっていて分けられない)。
- **アンプの入り切りの後の HDMI の絵**: kokeWM は同じモニタの flap で HDMI-A-2 を modeset し直さなくなった。絵が自分で戻るかをユーザーに聞く。黒いままなら、同じモニタの flap にも駆動し直しが要る。
- **s6-suspend**: 起床ごとに WARN でなく INFO「flip pending across a suspend for 1s」、要約の「flips late across a suspend: N」、head は 30 / 30 戻る。起床と activate の読みも約 1 ms。
- **s6-media**: 終了コード 0 と `census=ok`、`cleanup.txt` に mpv の TERM / KILL がなく mpv が kokeWM と一緒に終わる、ERROR「Failed to signal syncobj release point」がない。mpv の比は窓の出力で 1.0 か 2.4(境目にかかる間も。窓の出力は 1.5 倍のヒステリシスで替わる)、delayed は止めている間に毎秒 0.25 ほどまでと窓の出力が替わるたびに 1–2、V は 600 秒で約 595 秒、60 Hz の head は mpv がいる間毎秒 60 を出す。
- **ダイアログ**: dolphin の Shift+Del の確認が前に出てキーボードを持ち、Enter と Esc が効く。ダイアログを開いたまま dolphin を押すと dolphin が前に出てダイアログはそのすぐ前に残る。ある窓に打っている間に別のアプリが出したダイアログ(portal のファイル選択など)はキーを取らず、フォーカスの窓のすぐ後ろに親と一緒にいて Alt+Tab で届く。ダイアログのダイアログ(設定 → その下)も主の窓を前に出すと親の前に残る。
- **境目の enter の副作用**: 境目を越えるときと窓の出力が替わるときに、窓の出力の leave と enter が 1 組ずつ増えた。GTK、Qt、ブラウザの窓が境目でちらつくか組み直さないか。Qt は最も古く enter した出力を窓の画面にするので、境目にかかる Qt 5 のアプリは少ない側の整数のスケールを使うことがある(Qt 6 は fractional scale から取る)。
- 残したもの: モーダルのダイアログの親にフォーカスを渡すと(押すか Alt+Tab)キーは親へ行き、ダイアログは前のまま(KWin はモーダルのダイアログへ送る。xdg-dialog-v1 のモーダルの印はなく、ポリシーの側の後の項目)。C# の workspace は窓を 1 つずつ隠すので、ダイアログが親と別の workspace に見えたままになりうる。`.proto` の `World.stack` の注は「Front to back.」のまま(Rust の契約の文書が家族の規則を書く)。

### 15.11 U4 の間の求め: 窓のスナップ(2026-10-07)

U4(20:52 から)の間に、ユーザーが「ウィンドウスナップがほしいです。ドラッグして画面の上に当てたら最大、最大化の状態でウィンドウをドラッグすると通常のウィンドウに」と求めた。U4 を止めずに別の worktree で作り(ビルドは低いメモリの上限と低い優先度、試験は CPU のものだけ)、軽いレビューで 3 つ直した。

- **作ったもの**(3 の 17): 上の縁での予告(`SceneLayer::SnapPreview`、薄い青の半透明、当たらない)と落としての最大化(その出力の使える領域)。最大化した窓の移動で、10 px の後に覚えた大きさへ戻してポインタの下へ。`wm::snap`(純粋。閾値、上の縁の規則、つかんだ所)と `app::interactive::snap`。
- **レビューで直したもの**: クライアントが 100 ms より遅く大きさを返すと、窓がポインタから約 640 px 離れた(`Stage::Held` が遅れた大きさでもポインタの下へ置き直す)。最大化で始まった窓は戻る場所がなく、スナップし直すと出力の上の外へ戻りえた(最大化を出た所へ戻る)。VT の切り替えとロックが予告の出ている移動を最大化にした(落としに数えない)。
- **ユーザーの環境の上の縁**: HDMI-A-2(0,360)、DP-2(1920,0)、DP-4(4480,360)の 3 つの上の縁がどれもスナップし、DP-2 の中の y=365 はしない(L0 の試験)。
- **残したもの**: スケールの違う出力へスナップすると、置き直しが着くまで 1 フレームだけ前の出力のスケールで描く。落としてから最大化が着くまでの 100 ms の間に出力が変わると前の出力で最大化する。移動なしで出力の使える領域やスケールが変わると、次の動きまで予告の矩形が古い。
- **試験**: L0、L2(13 + 8)、L1(予告の層)。L3(予告の画素、`the_snap_preview_tints_the_usable_area_over_the_moving_window`)は、コミット(1b4fe94)の前に `check-gpu.sh` で通った(`check-cs.sh` の後に回し、GPU の試験を含む 2223 と e2e の 291 がすべて緑。`target/m2-snap/check-gpu.log`)。

### 15.12 M2 を閉じる作業と M3〜M6 の進め方(2026-10-08)

**ユーザーの決定(2026-10-08。推奨をすべて受けた)**:
1. M3〜M6 の実装の間、日常は Wayfire に戻り、kokeWM は決めた時間のセッションだけで使う(GPU の試験と e2e はその外で回す)。
2. デバイスロストからの復帰を M3-0 の最初に作る。
3. C# のホストに Roslyn(Microsoft.CodeAnalysis.CSharp、MIT)を入れるため、nuget.org からの restore を一度だけ許す(版を固定し、以後は `--no-restore`。M2 の決めること 3(a) と同じ扱い)。
4. 利用者が書く任意の GLSL のシェーダは、デバイスロストからの復帰、試用中の隔離、遅さの見張りがそろった後(M4 の後)に入れる。それまで(M3 と M4)は組み込みのシェーダとパラメータだけ。
5. M4 の効果の一覧は、ユーザーの今の Wayfire の構成(`~/.config/wayfire.ini`: animate の zoom / zap / squeezimize、wobbly、winshadows、cube、expo、vswitch など。blur は設定はあるが読み込んでいない)に合わせる。
6. マイルストーンごとの TTY のセッションを関門として残し、M4 の後に Wayfire から乗り換えるかを決める。M5 は M5a(予測のスケジューラ、VRR、直接スキャンアウト、カーソルプレーン。SDR)と M5b(色の管理、HDR のクライアント、YUV)に分ける。
7. 進め方: M2 を閉じる(U4 の判定、ADR-017–020、Codex の再レビュー、main へのマージ。マージはユーザーの承認)→ M3-0(準備)→ M3 → M4 → M5a / M5b → M6。
8. おまけ(同日の追加の求め): 「普通のカーソルは今まで通りのハードウェアカーソルでいいですが、カスタムデコレーションカーソル(C#で定義)も動作できるようにしてください。これはおまけです」。事実: 今の kokeWM はカーソルをすべて合成している(ADR-009 決定 1。カーソルプレーンは M5 の予定)。普通のカーソルは M5a でカーソルプレーン(SDR の出力。HDR の出力は ARGB8888 の制約で合成のまま、ADR-009)。C# で定義するデコレーションカーソルは合成で描く。

- **設計書 §0 からの逸脱: 窓のスナップ**(15.11、1b4fe94): §0 の「WM のスタイル」は「タイリングやスナップは後でポリシーとして足す」とする。U4 の間の求めで、スナップの規則(上の縁で最大化、最大化からの移動)を Rust(`wm::snap`、`app::interactive::snap`)に入れた。逸脱として記録する。計画: 契約 v2 で、スナップの領域をポリシーの宣言として出す。Rust は宣言を持ち、フレームごとの判定と予告の描画を続ける(移動の一歩ごとにポリシーに聞かない)。形は `docs/design/m3-plan.md` で決める。
- **片付け**: ADR-002 の追記と `third_party/smithay/README.md` を 4 つの patch に合わせた。ADR の一覧に ADR-017–020 を足し、「期限切れの意味論(M7+)」の行を ADR-018 に移した。どの `mod` も宣言していない `crates/kokewm-core/src/app/policy/in_process.rs` を消した。C# の手書きの源、MSBuild と NuGet の構成、koke-gpu のシェーダの源に SPDX のタグを付けた。リポジトリの根に README.md と COPYING(GPL-3.0 の全文)を置いた(m1a-plan の D7)。
- M3〜M6 の計画は `docs/design/m3-plan.md`(第 1 版、4 観点のレビューの後。X4 の計測は `docs/research/evidence/m3-x4/`)。

### 15.13 U4 の結果と M2 の完了条件の記録(2026-10-08)

U4 は 2026-10-07 20:52 から 2026-10-08 02:51 まで、4 回の実行で約 5 時間 46 分(53 分、0 分、5 分、4 時間 48 分。最後は 1b4fe94 のスナップ入り)。4 回とも終了コード 0、`census=ok`、validation の誤り 0、ERROR 0、コアダンプ 0。15 分ごとの census は、クライアントと窓が増えたときだけ増え、窓の数が同じ間は横ばい。ユーザーの判定:「機能以外の不満はないです」。記録は `docs/research/evidence/m2-u4/`。

U4 で見つけた小さなもの(M3-0 で片付ける): 終了の途中で C# のホストへの送りが `Broken pipe` になり、WARN の 1 行が出る(終了の間は INFO に下げる)。起動の `Unable to become drm master` は Smithay の上げで消える。

**完了条件(2.1)の記録**:

| 条件 | 判定 | 根拠 |
|---|---|---|
| 1 日本語入力 | 満たした | 本物の fcitx5-skk の e2e(foot に「日本語」、メニュー、再起動、押しっぱなし、1 万キー)。S6b の s6-ime(foot、gtk4-demo、thunderbird、dolphin、firefox、chromium、Electron、`kokectl ime restart`)が 0 で終わり、IME の不満はなかった。U4 の約 5 時間も fcitx5 を有効にして使い(InputMethod のサービスが動いていた)、不満はなかった。候補の窓の 1.5 と 1.0 の出力での位置は、個別には記録していない |
| 2 VK の判定 (a)(b)(c) | 満たした(偽の IM)。本物の fcitx5 は (b) と keymap の一致だけ | L2 の judgement_a / b / c。本物の fcitx5 の e2e は押しっぱなしと対のない press(b)と、VK の keymap が grab の keymap と同じことを見る。(a)(c) のクライアントへの keymap の数は本物の fcitx5 では数えていない |
| 3 復帰 | 満たした(ユーザーが縮めた hotplug の組で) | 偽物の上の各 100 回。S6a: VT 12、suspend 10、DPMS 20 回(40 の切り入り)、hotplug は 2.1 の 3 の注のとおり電源ボタン 3、AV アンプ 2、抜き差し 1。アンプで窓が動いた件は 8e15791 で直し、U4 の 1 回目では DP-2 の短い切れを出力を残して吸った。アンプの入り切りの実機の確かめは残る(15.10) |
| 4 クリップボードマネージャ | 満たした | e2e と S5 の s5-desk(cliphist) |
| 5 マウスルック | 満たした | e2e と S5 の s5-game(ゲームの名前は記録にない) |
| 6 混在スケール | 満たした | L2 の 1000 回、L3 の 100 回、S5 の目視、S6a の s6-scale(27 の変更) |
| 7 HDR の持続 | 満たした | S6a の s6-hdr-144(断り)、s6-hdr-on、s6-hdr-restart |
| 8 日常 | 満たした | U4 の約 5 時間 46 分、上の census、ユーザーの判定 |
| 9 ADR と文書 | 満たした(ステータスの確定は M2 の完了で。2026-10-09 にユーザーが承認した。15.14) | ADR-017–020(草案)と追記(3ad1df7)。architecture.md、ADR の一覧、設計書への注は 15.12 |

- **M2 の完了に残るもの**: Codex の見直し(2026-10-11 00:04 以後。M1a から m2 までの Claude だけで見たコミット、領域ごとに)と、その直し。main へのマージ(ユーザーの承認)。マージのときに ADR-017–020 と M2 の追記のステータスを確定する(ユーザーの承認)。M1a / M1b の後回しの文書(`target/m1a-completion-pending.md`)。(2026-10-08: 後回しの文書は書いた。m1a-plan の段階 5 の 13、m1b-plan の 15 章、証拠 `m1a-u1/` と `m1a-tty-s3final/`、設計書 v0.5 の注(ユーザーが確かめる)。ADR の照合とステータスはマージのとき)(2026-10-09: ADR のステータスはユーザーが承認し、設計書 v0.5 の注もユーザーが確かめた。残るのはマージ。15.14)
- 決定 11(m3-plan 12 章)のとおり、Codex の見直しが 10-13 までに終わらなければ、`m3` を `m2` から切って M3-0 の波 1 を始める。

### 15.14 Codex の見直しと直し(2026-10-08)

Codex の上限は同じ日に戻り(ユーザー)、計画(`target/m3-0/codex-review-plan.md`。決めることはユーザーがすべて推奨どおりに承認)のとおり、`main..m2` の 37 コミットを 10 の束に分けて 03:45–05:09 に回した。上限には当たらず、どの束も続きは要らない。記録は `docs/design/m2-codex-review.md`(束の記録、全部の指摘の表、波の中身、ユーザーの決定、残り)。

- **指摘**: 71 件(Codex: critical 21、major 31、minor 19)。仕分けの後は critical 6、major 9、minor 52、取り下げ 4(判定は、確か 65、推測のまま 1、重複 1)。ほかに確かめ役の気づき 1 件(B10-X1)。
- **直しの波 1**(23 件。e1b4cb6 でコミットした):
  - GPU と描画: 重なる upload の矩形(B1-02、critical)、外部の入力の書き手の fence(B1-01。統合のレビューで、クライアントの dmabuf は pre-commit の待ちに任せる形に改めた)、シェーダの interface の検査(B1-03、B1-04、B1-06)、ロストの後のスロットと `CompletionSource`(B1-07 の前半、B1-05)、`SyncFile::wait` の期限(B1-08)。
  - クライアントのバッファ: 寸法を見る前の shm の写し(B2-01、critical)、同期 subsurface の commit の上限(B2-04)、`mem_row_bytes` のあふれ(B2-05)。
  - TTY: 同じポートの別のモニタの mode の一覧(B3-07)、HDR のシンクの Static Metadata Type 1(B3-10)、MaxFALL ≤ MaxCLL(B3-11)。
  - 入力: 保留と lock の境(B4-01)、IM の commit の serial の上の端(B4-03)、ボタンの seat の数(B4-04)、`KeyboardReset` と VK のキー(B4-05)。
  - IPC: 1 つの接続による loop の占有(B5-01、critical)、ブロックする connect と kokectl の期限(B5-02)、ソケットの inode(B5-06 の部分 1)。
  - スクリプト: `policy-host.sh publish` の消す範囲(B10-02)、指紋の読めない事実(B10-08)。
  - 門: `check.sh`、`check-cs.sh`、`check-gpu.sh` が緑、指紋は前後で同じ。セッションの始めと終わり、VT、KMS の commit、libinput に触る critical の直しはないので、TTY の回帰は S7a で見る(m3-plan 7.1)。
  - 文書: `docs/architecture.md`、ADR-005、008、014、015、017、019、020 の追記(決定は変えない)、m3-plan の 1.4、5 章、7.1、11 章、13.5。
- **この計画の文の直し**(仕分けの副産物):
  - 15.13 の「起動の `Unable to become drm master` は Smithay の上げで消える」: 消えるのはレンダーノードの 1 回だけ(upstream 30eb0c8)。主ノードの 1 回は上げの後も残り、それが正しい状態(kokeWM の DRM の fd は unprivileged なので、pause は master の ioctl を出さない)。`docs/research/evidence/m2-u4/README.md` の WARN の項も同じ(B3-04。M3-0 の Z1 の条件に書いた)。
  - 14.1 の CP-M2-0 の注の「`check.sh` は … `DBUS_SESSION_BUS_ADDRESS` を外す」は、住所の変数を外すだけで、HOME と `XDG_RUNTIME_DIR` はユーザーのまま。起こしたプログラムをデスクトップから隔てるのは、試験ごとの Sandbox と環境を消した起動(B10-06。門の側の守りは M3-0 の Z12)。
- **ユーザーの決定**(2026-10-08。記録の 10 章の問いに、すべて推奨どおり): drm-ffi を写して patch を当てる(B3-01)。Smithay の patch 5 を今足し、破棄の次の commit で装飾を外す(B6-05)。B2-02 と B6-06 は M3-0 の Z1 で直す(B2-02 はマージの条件 2 の例外)。B3-03 は記録だけ。fail-closed(B2-03)と unlock でのキーの上げ(B4-02)を入れる。ホストの付随の命令(B6-03 の残りと B9-01)は今の意味を ADR-018 に書き、形は Z7 で決める。M3-0 と M3 へ回す: B3-05 は Z16、B5-03 と B5-04 は H4(group を終わらせる範囲も決めた)、B6-04 は R4b、B10-10 と B10-13 は R2b、B9-03 は H1。B7-02 の後に残る振る舞いは記録だけ(M3 の候補)。B10-06 の門の環境で HOME は移さない。計測は回さない(shm の測り直しは S7a の基準線が兼ねる)。
- **直しの波 2**(31 件。47ca2f8 でコミットした。記録の 11 章):
  - 確かな critical: drm-ffi 0.9.1 の `get_connector` の一時の mode(B3-01。`third_party/drm-ffi` に写して patch。同じ patch で 2 回の ioctl の受け皿の B3-02 も)、深い dialog の鎖の regroup(B6-01。O(n log n)、再帰なし)、lock の上に描かれる cursor surface(B8-01。lock の始まりで求めを戻し、lock の間は lock のクライアントの surface だけ)。
  - 確かな major: xdg の装飾の destroy(B6-05。Smithay の patch 5)。
  - シェルと契約: 親が去った dialog の付け替え(B6-02)、答えのときの activation の門(B6-03)、種類の違う答え(B9-02)。
  - 同期と入力: 待ちを作れない commit は当てずにクライアントを切る(B2-03)、unlock の前にキーを lock の上で上げる(B4-02)。
  - 描画: シェーダの段取りは検査してから置く(B8-02)、PQ の scale の溢れを断る(B8-03)。
  - プロセスと設定: 見張れない子の SIGKILL と刈り取り(B5-05)、終了で IPC を Wayland の flock の内で消す(B5-06 の部分 2)、子に渡す fd(B5-07)、刈った子の SIGKILL のタイマ(B5-08)、設定のディレクトリの置き換え(B5-09)、X のロックとソケットの inode(B5-10)、systemd の値だけの引用(B10-X1)。
  - 出力: 実行中の変更と電源がシリアルのあるモニタについて行く(B7-02)、フリップで断られた DPMS の切り(B7-03)、`outputs.toml` の最初の書き込みと `--save` の symlink(B7-04、B7-05)、帯域の拒否の試験(B7-06)。
  - ネストと道具: 起動の roundtrip の期限と終了コード 5(B10-04)、形式表の読みの上限(B10-09)、`tty-run.sh` の手伝いの止め方(B10-03)、後片付けのセッション(B10-05)、U4 のマネージャの読みの失敗(B10-07)、`Sandbox::contains` の symlink(B10-11)、`check-forbidden.sh` のファイル(B10-12)。
  - 門: `check.sh`(試験 2695。写した drm-ffi の 25 を含む)、`check-cs.sh`、`check-gpu.sh`(GPU と core の試験 2348、e2e 305)が緑、指紋は前後で同じ。B3-01 はセッションの始めのコネクタの読みに触る critical の直しなので、マージの前に短い TTY のセッションをする(計画の決めること 3)。ほかは S7a で見る(m3-plan 7.1)。
  - 文書: `docs/architecture.md`、ADR-002 と ADR-007(drm-ffi と patch 5)、ADR-013、015、017、018、019、020 の追記(決定は変えない)、m3-plan の 1.4、5 章、7.1、9 章、11 章。
- **R と直しの波 3**(2026-10-08。記録の 12 章): 9e9a2dc..47ca2f8 を Codex に見せた(14:37–14:42)。4 件(major 2、minor 2)。R-01(B2-02)は Z1 のまま。Codex は延期を「main が Z1 まで explicit sync のクライアントに使われない」間だけ受け入れられるとした。R-02(作り直した xdg の装飾に configure が届かない。Smithay の patch 5 を広げた)と R-04(B2-03 の待ちを作れない側の試験)は波 3 で直した。R-03(スクリプトの後片付けと同じセッションの中の PID の再利用)は M3-0 の Z12 へ。取り下げと回したものは、Codex がどれも妥当とした。波 3 の差分は R2 で Codex に見せ、新しい指摘はなかった。波 3 は 96b6baf でコミットした。
- **残り**(記録の 11.4、13 章、14 章):
  - 確かな critical はない。確かな major は B2-02(= R-01)だけで、Z1 で直す(マージの条件 2 の例外。R-01 の条件つき)。
  - B9-UD1 の (a) のうち、`IPolicy.cs` と failover の doc と、今の意味を固める試験はまだ(ADR-018 の確定の前に)。B3-01 の Miri での確かめ(ネットの取得の後)。(2026-10-08: B9-UD1 の (a) の残りはマージの前の文書のコミットで入れた。下)
  - R2 の仕分けと波 3 のコミット、マージの前の短い TTY のセッション、`main` へのマージ(ユーザーの承認)。マージのときの ADR は 15.13 のとおりで、後に回した M1a / M1b の ADR の照合と承認も一緒にする(計画の決めること 5)。(2026-10-08: R2 は新しい指摘なし、波 3 は 96b6baf、TTY のセッションは下。そのセッションで分かった `tty-run.sh` の直し A と C も入れた。残るのは、マージと ADR のステータスの確定)(2026-10-09: ADR のステータスは確定した。下)
- **マージの前の TTY のセッション**(2026-10-08 17:14–17:44、96b6baf の session のビルド。記録は `docs/research/evidence/m2-premerge/`、`m2-codex-review.md` の 14 章の 4): s5a-check は終了コード 0 で、写した drm-ffi のコネクタの読みで 3 枚とも名前が出た。s6-vt-auto は終了コード 0、VT の往復 10 回、`census after resume changes=[]` が 10 回、取りこぼし DP-2 6 / 31336(5 はクライアントの遅れ)。s6-dpms は kokectl の電源の命令 40 個がどれも 0、切り 40、入れ 40、HDR の色の戻しと census は ok だが、`done` の後にユーザーが終了のバインドを押さなかったので 1200 秒の TERM で終わり、終了コード 124(この実行は数えない。DPMS の部分は終わっていた)。**Wayfire の側**: s6-vt-auto の 1 回目の往復の間に、Wayfire は seat を受け取った直後から 3 つの出力の commit をすべて「Invalid argument」で断られ、戻らなかった(セッションの後にクライアントと一緒に落ち、ユーザーはログインし直した)。それまでの 28 回の引き継ぎでは起きていない。原因は分かり、kokeWM の回帰ではない(記録は証拠の README と `m2-codex-review.md` の 14 章の 4): (1) Wayfire の wlroots 0.20.2 は、VT の pause で CRTC を切れないとコネクタの CRTC の記録を残し、resume でカーネルの割り当てを読み直さない(upstream の 0f255b46 が 0.19 で resume の reset を消した回帰)。Wayfire はこの日の DPMS と hotplug で割り当てを DP-2 269、HDMI-A-2 387、DP-4 151 に変えていて、テキストの VT の fbcon が DP-2 151、HDMI-A-2 269、DP-4 387 に戻し、kokeWM はそれを保った。3 つの巡回なので Wayfire の commit はどれも EINVAL になる(10-07 は割り当てが同じだった)。(2) `tty-run.sh` の `find_desktop_vt` が closing のセッションの VT2 を取り、10 回の引き継ぎはどれもテキストのログイン(VT2)へ行った。Wayfire はユーザーが手で自分の VT(VT4 と推定)に移ったときに壊れた。kokeWM の pause と resume の 10 回は B3-01 の証拠のまま使える。扱い: `tty-run.sh` の直し A(デスクトップの VT を logind の `State` で選び、その VT にほかのセッションがあれば FAIL)と C(`desktop.log` に Wayfire の出力の行を残し、同じ行の繰り返しを縮める)はマージの前に入れた。割り当ての門 B は M3-0 の Z12、kokeWM が始める VT の切り替えの前に経路を外す D(任意)は M3-0 でユーザーと決める。wlroots への報告はユーザーが決める(草案は git の外の `target/premerge/wlroots-report-draft.md`)。((2026-12-10)報告しない(基本的には): judgment-log 150 章の J-12538、J-12559)
- **マージの前の文書**(2026-10-08。1 つのコミット):
  - B9-UD1 の (a) の残り: 試験 `app::policy::tests::commands_sent_ahead_of_a_late_answer_still_apply`、failover の module doc の一文、`IPolicy.cs` の `Decide` と `TakeCommands` の doc(`m2-codex-review.md` の 14 章の 3)。
  - ADR-001–020(ある 18 本)の照合: それぞれに「追記: M2 の完了の照合(2026-10-08)」(ADR-003 は「M1b と M2 の完了の照合」)を足した。決定とステータスは変えていない。ずれた行番号と、決定の文の取り違えはその場で直し、追記に書いた。決定がコードと合わなくなったもの(ADR-009 の決定 4 のカーソルの関門)と、追記の規則とコードが違うもの(ADR-012 の M1a の追記の 1、ADR-014 の決定 2)は、追記に事実だけを書き、扱いはマージのときにユーザーが決める。
  - M1a / M1b の後回しの文書: m1a-plan の段階 5 の 13、m1b-plan の 15 章、証拠 `m1a-u1/` と `m1a-tty-s3final/`、設計書 v0.5 の注(ユーザーが確かめる)、open-questions-and-changelog の「v0.4 → v0.5 の注」。
  - ADR のステータスは、マージのときにユーザーの承認で確定する(案は git の外の `target/premerge/adr-status-proposal.md`)。
- **ADR のステータスの確定とユーザーの決定**(2026-10-09。記録は `m2-codex-review.md` の 14 章の 5): ユーザーは ADR のステータスの案と、照合で回したもの(A1–A11)、設計書 v0.5 の注(D4)に「全部すすめで」と答えた(推奨どおり)。
  - ステータス: ADR-004、008、014、015、017–020 を承認済みにし、M1a、M1b、M2 の草案と追記を確定した。ADR-012 は M1a の追記の 1 を含めて確定。ADR-016 は一部置き換え済み(決定 3 → ADR-019、決定 8 の終了 → ADR-017)。ADR-009 は提案のまま(S4 の問い (v) の記録がない)。一覧は `docs/adr/README.md`。
  - 決定は各 ADR の「追記: M2 の完了でのユーザーの決定(2026-10-09)」(ADR-001、002、003、009、012、014、015、016、019、020)。コードの変更は `crates/koke-gpu/src/format.rs` の wlroots の MIT の表記とタグ(A1)だけで、ほかは M3-0 に回した: Z1 で ADR-002 の決定 2 を置き換える新しい ADR、Z10 の REUSE.toml が生成物 2 つを覆う、Z17(ADR-009 の関門のカーソル)、Z18(ADR-012 の `geom_bridge` の変換)、Z19(補助のコマンドの `posix_spawn`)。H4 は ADR-020 決定 1 を置き換える新しい ADR にする(m3-plan)。
  - 設計書 v0.5 の注は書いたとおりに受け入れた(印を「ユーザーが確かめた(2026-10-09)」にした)。M1a / M1b の後回しの控えも閉じた(m1a-plan の段階 5 の 13、m1b-plan の 15 章)。
  - 門: `cargo fmt --all --check` と `check.sh` が緑(試験 2702 本、失敗 0、飛ばし 8。`target/premerge/final-check.log`)。残るのは、マージの前の文書のコミットと `git merge --ff-only m2`(ユーザーの承認)。

## 付録 A. 既定のバインド(案。WF に合わせた。Mod は Super)

| 層 | キー | 動作 |
|---|---|---|
| 緊急 | Ctrl+Alt+F1–F12 | VT 切り替え(TTY。lock 中も効く) |
| 緊急 | Mod+Ctrl+Shift+Escape | shortcuts-inhibit の切り替え |
| 緊急 | Mod+Ctrl+Shift+P | ポリシーを FloatingPolicy に退避 / C# に戻す |
| 緊急 | Mod+Ctrl+Shift+I | IME の迂回 |
| 緊急 | Mod+Ctrl+Shift+R | fcitx5 の再起動 |
| 設定 | Mod+Shift+E を 2 秒以内に 2 回 | 終了(lock 中は効かない) |
| 設定 | Mod+Return / Mod+R / Mod+Shift+Return / Mod+F | alacritty / `wofi --show drun` / `wofi --show run` / dolphin |
| 設定 | Mod+Shift+Escape | lock(swaylock) |
| 設定 | 音量と明るさのキー | 設定のコマンド(リピートあり) |
| ポリシー | Mod+Q、Alt+F4 | 閉じる |
| ポリシー | Mod+Up / Mod+Down | 最大化 / 戻す |
| ポリシー | Alt+Mod+F | fullscreen |
| ポリシー | Alt+Tab / Alt+Shift+Tab | 窓の巡回(最小化と隠した窓も。Alt を離して確定) |
| ポリシー | Mod+O / Shift+Mod+O | 次の出力へフォーカス / 窓を送る |
| ポリシー | Mod+左ドラッグ / Mod+右ドラッグ | 移動 / リサイズ |
| C# の既定 | Ctrl+Mod+矢印 / Ctrl+Shift+Mod+矢印 | workspace(決めること 6 の (a)) |

## 付録 B. 設定の例

```toml
# config.toml
[input.keyboard]
layout = "jp"
model = "pc105"
repeat = { delay_ms = 400, rate_hz = 40 }

[input.pointer]
accel_profile = "flat"
natural_scroll = false

[bindings]
mod = "auto"                       # TTY は Super、ネストは inhibitor があれば Super、なければ Alt
"Mod+Return" = { spawn = ["alacritty"] }
"Mod+R" = { spawn = ["wofi", "--show", "drun"] }

[[startup]]
command = ["waybar"]

[[startup]]
command = ["swayidle", "-w", "before-sleep", "swaylock -f"]   # 任意(WF では切)

[power]
dpms_timeout = 2700
disable_on_fullscreen = true

[session]
import_environment = false         # U4 の (a) だけ true

[cursor]
theme = "default"
size = 24

[ime]
command = ["fcitx5"]

[policy]
# scripts/policy-host.sh publish が置く既定のポリシー(`section` が絶対パスでこの節を書く)
host = ["env", "DOTNET_EnableDiagnostics=0", "dotnet", "target/tty-subject/policy/Koke.Policy.Default.dll"]

[selection]
primary = false
```

```toml
# outputs.toml(モニタごと。kokectl --save が書く)
[[output]]
match = { make = "…", model = "27M2V", serial = "…" }
mode = "3840x2160@143.998"
scale = 1.5
position = [1920, 0]
hdr = false
sdr_white = 203

[[output]]
match = { connector = "HDMI-A-2" }
mode = "1920x1080@60"
scale = 1.0
position = [0, 360]
```
