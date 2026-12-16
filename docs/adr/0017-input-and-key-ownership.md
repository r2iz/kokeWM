# ADR-017: 入力とキーの所有(IME の中継を含む)

- ステータス: 承認済み(2026-10-08、M2 の完了で照合)。M3-0 の Z1 の Smithay の上げの追記(2026-10-09)と M3 の R4b の追記(2026-10-10。popup の grab と drag の serial)あり。CP-M3-1a の D2-3 の追記(2026-10-10)あり。M3 の R5 の追記(2026-10-10。打鍵の道具の VK の keymap)あり。M5a の始めの Smithay の上げの追記(2026-10-15)あり
  - m2-plan.md 10 章の ADR-017 に基づき、ブランチ `m2` の 1b4fe94 のコードと照らして書いた。計画とコードが違うところはコードのとおりに書き、計画の項目を注にした。
  - M2 の完了の照合は M2 の完了(2026-10-08、U4 の判定の後)で行った(追記)。
  - 設計書 §6.1 の「キーの経路」(VK は Smithay のものを条件付きで使い、だめならソフトフォーク)と、§5.1 の `ime` が持つ「キーの所有権台帳」を置き換える。
  - ADR-013 決定 12(ネストでのホストの入力の転送は未決)を閉じる。ネストの側の細部は ADR-013 の追記「M2」にある。

パスの略: `KC/` = `crates/kokewm-core/src/`。`SU/` は README の表記のとおり。

## 背景

- M1 までの kokeWM には入力がなかった。seat は装置のない `wl_seat` で、フォーカスの型は `WlSurface` だった(m2-plan 1.1)。M2 で、TTY の libinput、ネストのホストの seat、試験の注入の 3 つの源から入力が来る。
- Smithay 928d4a9 のキーボードの事実(m2-plan 1.2。research-smithay とレビューで確かめた)。
  - filter の答えは `Forward` と `Intercept(T)` だけで、xkb の状態は filter の前に進む。後から流す道は `input_forward` だけで、流す時点の修飾子を送る。Smithay を通した後で保留して流すと、Shift が落ちる。
  - 別の源がすでに押しているキーの press は飲まれ、filter も forward もない。
  - Smithay の VK は filter、grab、押下の台帳を通らず、キーのたびに VK の keymap をフォーカスへ送る。
  - キーボードの grab の枠は 1 つで、Smithay の IM の grab は xdg_popup の grab に置き換わる。キーボードのない seat で IM / VK は panic する。
  - `PopupKeyboardGrab` は、フォーカスの移動と grab の終わりを自分の `input` の中でしか見ない。
  - `Keycode` は evdev + 8。VK とホストの `wl_keyboard` は evdev の値で来る。
- fcitx5 の事実(X3。`docs/research/evidence/m2-x3/`、m2-plan 14.4)。
  - Wayland の接続は `WAYLAND_SOCKET` だけでも 1 つ。
  - grab で受けて VK で返したキーの VK の release を、物理の release が grab へ行った**後で**送る。VK の press のない VK の release も送る(smoke で 47 回)。
  - VK の `modifiers` は、受けたばかりの grab の modifiers の写し。
  - activate ごとに新しい grab と VK を作り、deactivate で離す。grab の始めに本物の keymap が要る(`no_keymap` だと待つ)。
  - `get_input_popup_surface` に同じ wl_surface を使い回す。
- ユーザーの環境: xkb `jp`、fcitx5-skk、WF のバインド(Super と Alt を使う)、WF は shortcuts-inhibit の plugin を読み込む(m2-plan 1.3)。

## 決定

1. **入力は 1 つの語彙と 1 つの道にする。**
   - 語彙は `input::InputEvent`(`KC/input/mod.rs`): `Key { code, pressed, time_us, source }`、`PointerMotion`、`PointerRelative`、`PointerMotionAbsolute`、`PointerButton`、`PointerAxis`、`Gesture`、`KeyboardReset { held }`、`PointerReset`、`PointerLeft`、`DeviceAdded`、`DeviceRemoved`。
     - `code` は xkb の keycode(evdev + 8)。`source` は `KeySource::Physical`(バックエンドの装置)か `KeySource::Auxiliary(n)`(kokeWM が番号を振った VK)。
     - ネストだけの事象は持たない。ホストの enter / leave も TTY の pause / activate も、一般の形(`KeyboardReset`、`PointerLeft`、`PointerReset`)で表す。
     - 出力の ID(`OutputId`)も `input` に置く(app より下)。依存は backend → `input` ← app の一方向。
   - 源は 4 つ: `backend::tty`(libinput)、`backend::nested::host_input`、testkit の注入、`app::ime::virtual_keyboard`(VK のキー)。どれも `app::input::handle` を通る。
   - TTY の pause と activate では `KeyboardReset { held: [] }` と `PointerReset` を流す(`KC/app/tty/input.rs`)。押していたキーは `KeyboardHandle::input(Released)` の普通の経路で離れ、ボタンも押した順に離れる。
   - ポインタも同じ `handle` を通る。どのモーションも `input::constraint::ConstraintGate` を、制約の有効化 → 相対の送出 → 位置の順で通る(m2-plan 1.4 の cosmic-comp #2255)。

2. **キーの段は Smithay の `KeyboardHandle::input` の filter の中で `KeyRouter::route` が決める**(`KC/input/keys.rs:101`)。
   - 段 1 緊急の組: keycode と今の修飾子で見る(決定 6)。
   - 段 2 バインド: `BindingTable::find`(決定 5)。lock 中は `when_locked`、shortcuts-inhibit の間は `when_inhibited` の旗のバインドだけが合う(`RouteContext::allows`、`KC/input/keys.rs:44`)。計画の段 3(shortcuts-inhibit)は、この旗の検査になった。
   - 段 4 IM の grab: `RouteContext.im_grab` のとき。`im_grab` は「seat の IM に grab があり、relay が active で、lock しておらず、迂回していない」(`State::input_method_grabs_keys`、`app::ime::grab`)。lock 中は段 4 を飛ばす。
   - 段 5 クライアント: `Forward`。
   - filter の答え: `Client` は `Forward`、`InputMethod` は grab に送って(serial はそのキーのもの)`Intercept`、`Swallow` は `Intercept`、`Action` は `Intercept(Some(action))`。
   - 動作は filter の外で行う(`KC/app/input.rs:455` の `run`)。ポリシーのバインド、ポリシーの退避、inhibitor の切り替え、IME の迂回、設定の再読込はその場で。終了は 2 秒以内の 2 回目の press で(`input::exit::ExitConfirm`)。それ以外(VT の切り替え、`Spawn`、fcitx5 の再起動、確定した終了)は `State::take_actions` に積み、ループが dispatch の後に `app::actions::carry_out` で `BackendControl` と `Launcher` に渡す。
   - どの段のキーでも、修飾子が grab に送ったものと変われば grab に送る(`send_grab_modifiers`)。クライアントへ行かなかったキーが修飾子を変えたら、キーボードのフォーカスに seat の修飾子を送る(`advertise_modifier_state`)。修飾子がすべて離れたら、ポリシーに `ModifiersReleased` を知らせる。
   - 計画との差: 計画 3 の 2 の「段 0 装置の振り分け」は作っていない。段の番号は計画のまま(1、2、4、5)にした。

3. **KeyRouter の台帳は、段 1、2、4 が取った press だけを持つ**(`KeyRouter::taken`)。
   - その release は持ち主へ行く(段 1、2 は `Swallow`、段 4 は `InputMethod`)。間で lock、inhibitor、grab、バインドが変わっても変わらない。`set_bindings` も持ち主を変えない。
   - release の来なかった press は、同じキーの次の press で忘れる。
   - クライアントへ流した press は Smithay の持ち物(キーボードの押下の集合と `enter` の keys)で、写さない。
   - 合成の release は IM の grab にだけ送る(`KeyRouter::im_released`、決定 8)。その本当の release は後で `Swallow` になる。
   - 物理のキーをクライアントに離させるときは `KeyboardHandle::input(Released)` で流す(`KeyboardReset` の扱い、`KC/app/input.rs:435`。VK のキーは決定 10)。Smithay を迂回して `wl_keyboard` を書かない。
   - 台帳を設計書の `ime` から `input` へ移した。IM の grab だけでなく、緊急の組とバインドの press も同じ台帳が持つためである。

4. **ポリシーの callback のバインドの答えを待つ間は、生の事象を Smithay の前で保留する**(`input::hold::HoldQueue`、`KC/app/input.rs:148`)。
   - 保留するのは `PolicyLink::awaits_binding` のときだけ。組み込みの FloatingPolicy は呼び出しの中で答えるので、何も保留しない。
   - 上限は 64 件(`KC/input/hold.rs:14`)。キーとボタンは順に持ち、続く同じ種類のモーション(装置の相対、`PointerRelative`、同じ出力の絶対)はまとめる。あふれたら WARN を出し、保留の全部とその事象を流す。
   - 答えが来るか、期限(binding は 50 ms。ADR-018 決定 2)が過ぎると、`release_held` が順に普通の経路へ流す。次の `handle` の最初と、ループがポリシーの接続とタイマを扱った後(`State::follow_policy`。`policy_readable`、`policy_writable`、`close_policy`、`policy_due`)に走る。
   - 保留の間も、物理のキーの緊急の組の press は先に処理する(CP-M2-1 の N2 を閉じた)。修飾子は「保留が流れた後に押されているキー」(`HoldQueue::keys_down`)の seat の keymap の 1 段目の keysym から `Mods::held_by` で決める。ルータはそのキーをその修飾子で段 1 で取る。
   - VK のキーも保留で順を待つ(緊急の組のキーでも)。保留の間に VK が消えたキーは捨てる。
   - 計画 3 の 2 のとおり `KeyRoute::Hold` は作らない。

5. **バインドの書き方、層、照合**(`input::binding`、`input::table`)。
   - 書き方は 1 つの `BindingSpec::parse(text, ModKey)` で、設定とポリシーの宣言の両方が使う。`Mod` は Super か Alt。キーは xkb の keysym の名前か、xkb の keycode の `code:N`(N ≥ 8)。修飾キーやロックのキーの keysym(`Super_L`、`ISO_Level3_Shift`、`Caps_Lock` など)はキーにできない(`ModifiersOnly`)。修飾子だけのバインドは作らない。
   - 旗(`BindingFlags`): `repeat`、`when_locked`、`when_inhibited`、`ime_key`。
   - 層は 緊急 > 設定 > ポリシー(`Tier`、`KC/input/binding.rs:142`)。表は、同じ鍵を同じか強い層が持つバインドを断り、弱い層のものは押し出す(`BindingTable::insert`、`KC/input/table.rs:82`)。緊急の組の鍵(us と jp の keysym と keycode)はどの層にも結べない。設定を先に入れるので、ぶつかるポリシーの宣言は理由つきで断られる(ポリシーには `BindingsRefused` で知らせる。ADR-018 決定 11)。
   - IM のキー(keysym が Kanji…Hangul_Special の範囲)は `ime_key` のバインドだけが結べ、そのキーには `ime_key` のバインドだけが合う(keycode のバインドが jp の Zenkaku_Hankaku を取らない)。ポリシーの宣言は `ime_key` を持てない。
   - 照合は強い層から。層の中では、修飾子を当てた keysym → 1 段目の keysym → keycode の順で、修飾子は完全一致(`BindingTable::find`、`KC/input/table.rs:113`)。jp の `Super+Shift+2` は 1 段目の keysym で `Mod+Shift+2` に合う。
   - バインドのリピートは自前のタイマ(`input::repeat::BindingRepeat`)。`repeat` の旗のバインドだけが、キーボードのリピートの遅れと速さで繰り返す(既定は 600 ms / 25 Hz。設定の `[input.keyboard] repeat` が両方に効く)。1 度に 1 つ。そのキーの release、別のキーの press、`set_bindings`、文脈でもう効かないこと(押している間に lock か inhibitor が始まった)で止まる。緊急の組は繰り返さない。
   - 終了のバインドは 2 秒以内に 2 回(`input::exit::ExitConfirm`)。`when_locked` と `repeat` を付けられない。lock は 1 回目を忘れる。
   - Mod+左ドラッグ / 右ドラッグ(移動とリサイズ)は kokeWM のポインタのバインド(`app::interactive`)で、設定の Mod を使う。ポリシーの宣言ではない(ADR-018 決定 2)。

6. **緊急の組と lock の規則**(`input::emergency`、`app::lock`、`app::focus`)。
   - 緊急の組は固定: Ctrl+Alt+F1–F12(VT の切り替え)、Mod+Ctrl+Shift+Escape(shortcuts-inhibit の切り替え)、Mod+Ctrl+Shift+P(FloatingPolicy への退避と戻し)、Mod+Ctrl+Shift+I(IME の迂回)、Mod+Ctrl+Shift+R(fcitx5 の再起動)。
   - keycode と修飾子の完全一致で見る(`emergency::find`、`KC/input/emergency.rs:94`)。配列、バインド、lock、inhibitor、IM のどれにも取られない。保留の前にも見る(決定 4)。
   - lock 中: キーボードは lock の surface か、cover だけの間は無し(`focus::LockFocus`)。relay にはフォーカス無しを渡し、text input は leave、IM は deactivate になる(決定 11)。段 4 を飛ばし、grab が取っていたキーには合成の release を送る。バインドは `when_locked` だけが効き、終了は効かない。ポリシーの窓のフォーカスの変化は `wm` に残り、解除で activated として見せる。activation は解除まで遅らせる(`app::activation`)。
   - 計画との差: 計画 3 の 7 は lock 中に効く緊急の組を「VT」とだけ書いた。コードでは 5 つの組すべてが lock 中も効く。ユーザーはこれを今のままとした(2026-10-08)。

7. **キーボードの持ち主は純粋な `app::focus::effective` が決める**(m2-plan 3 の 15)。
   - `wm::Focus` はポリシーの窓のフォーカスだけを持つ。持ち主は `effective(lock, exclusive_layers, popup_grab, layer_focus, wm_focus)` で、lock → exclusive の layer の surface → on_demand で渡した layer の surface → wm のフォーカスの窓の順。popup の grab は、その親が持ち主のとき(または親が layer の surface で exclusive の surface がないとき)に持ち主を取る。
   - `follow_focus` が持ち主の surface を Smithay のキーボードのフォーカスにし(Smithay のフォーカスの型は `WlSurface` のまま)、wm のフォーカスの窓を xdg の activated にする。
   - **キーボードを失わない**(`app::seat`): `seat0` に最初にキーボード、次にポインタを足し、どちらも外さない。キーボードはどの IM / VK の global よりも先に作る(`State::new` の `AppSeat::new` は `Ime::new` より前)。最初の keymap は xkbcommon の既定(`XKB_DEFAULT_*` が決めうる)で、作れなければ WARN で pc105 / us。設定の `[input.keyboard]` の keymap が作れなければ、起動でも再読込でも WARN で今の keymap のまま(`State::set_xkb`)。

8. **IM の grab は Smithay の grab の枠に入れない**(`app::ime::grab`、`protocols::input_method_v2`)。
   - Smithay の IME の State(`InputMethodManagerState`、`TextInputManagerState`、`VirtualKeyboardManagerState`)は作らない。text-input-v3、input-method-v2、VK は自前のシェル(決定 10、11)。
   - grab のキーは段 4 で KeyRouter が奪い、`KeyboardGrab::key` で送る。
   - grab の始めに、本物の keymap、repeat_info、modifiers(押している修飾を含む)を 1 回ずつ送る。`no_keymap` は送らない。Smithay は keymap のファイルを出さないので、同じ名前から自分でコンパイルする(`GrabKeymap`)。設定が変えたら、変わったものだけ送り直す。
   - grab がキーを取らなくなったら(deactivate、grab の release と置き換え、IM の死、lock、迂回)、ルータが取った press を手放し(`im_released`)、まだある grab にだけ合成の release を送る。release した grab と死んだ IM の grab には送らない(本当の release は台帳が飲む)。deactivate では、relay が IM に deactivate を送る**前に**送る(fcitx5 は deactivate で grab を離し、後から来る release を捨てて、聞かなかったキーを繰り返しうるため。m2-plan 段階 7 の I8)。
   - grab の始まる前に押していたキーは grab のものではなく、その release は press の行った先へ行く。
   - 計画との差: m2-plan 14.4 の「I3 へ」は「IM が死んだら合成の release」と書いた(X3 の sway はクライアントへ送った)。kokeWM はどこへも送らない(grab は IM とともに消える。3 の 2 どおり。m2-plan 15.5 の I2 + I3 + I4)。

9. **popup の grab は kokeWM が掛け、kokeWM が終わらせる**(`app::popups`。m2-plan 3 の 3、3 の 18)。
   - Smithay の `PopupManager` と `PopupGrab` を使う。掛けるときは、ポインタに `PopupPointerGrab` → キーボードのフォーカスを grab の最上位の popup へ → キーボードに `PopupKeyboardGrab` の順(`KC/app/popups.rs:228-230`)。`grab_popup` はフォーカスを動かさないためである。
   - grab は、`effective` でキーボードを持つ間だけ続く。クライアントが popup を閉じたとき、クライアントの外の press(Smithay のポインタの grab が閉じる)、キーボードを失ったとき、窓が見えなくなったとき、別の grab がポインタを取ったときに終わり、キーボードはそのときの持ち主に戻る。
   - kokeWM は grab の始末を、次のキーでなく、フォーカスを追うたびと press のたびに行う。段 4 が奪ったキーは `PopupKeyboardGrab::input` を通らないためである。
   - IME 中に開いたメニュー(popup の grab)は、text input が disable すると矢印と Enter を受け、閉じて enable し直すと新しい grab がキーを取る(`KC/app/ime/grab/tests.rs`)。

10. **VK は自前の `zwp_virtual_keyboard_v1` にする**(`protocols::virtual_keyboard`、`app::ime::virtual_keyboard`、`input::keys::virtual_keys`)。設計書 §6.1 の「Smithay の VK を使い、だめならソフトフォーク」を替える(m2-plan 3 の 4)。
    - global は `ClientCaps::VIRTUAL_KEYBOARD` を持つクライアント(kokeWM が起動した fcitx5、決定 12)にだけ見せる。
    - VK の keymap は当てない。キーは seat の keymap で読む。keymap が seat のものと違うか読めなければ、VK ごとに 1 回 WARN(大きさだけ)。VK の `modifiers` は渡さず、クライアントには seat の修飾子を送る。keymap の前の `key` と `modifiers` はプロトコルの誤り `no_keymap`。
    - キーは `InputEvent::Key { source: Auxiliary(n) }` として `input::handle` へ入る(決定 4 の保留も通る)。どの段も通らない(バインドにも grab にも行かない)。idle の活動に数えない。
    - press の行き先は press のときに決める(`KeyRouter::virtual_press`、`KC/input/keys.rs:154`):
      - そのキーの seat の press をルータが取っている(IM が grab で受けたキーを VK で返す): `Forward`。`input_forward` で、xkb を動かさずフォーカスへ。
      - seat が押していない: `Source`。`input_from_source(KeyboardSource::Auxiliary(n))` で、VK 自身のキーとして xkb を通してフォーカスへ。
      - seat が押していて、クライアントがその press を受けている。またはどれかの VK がそのキーをもう押している: `Drop`。
    - VK の release は、その VK の press と同じ先へ。press のない release は捨てる。
    - VK が消えたら(`release_virtual_keys`): `Forward` のキーは `input_forward` の release を今のフォーカスへ、`Source` のキーは Smithay の `release_source` が離し、修飾子を grab に送る。Smithay は後のフォーカスへ `enter` の keys で押下を渡しているので、必ず対になる。
    - 計画との差: 計画 3 の 4 の「seat がすでにその keycode を押しているか」で分ける規則は、X3 で誤りと分かり直した(m2-plan 14.4)。14.4 の「VK が消えたときの release は、そのクライアントの leave の後は捨てる」は、判定 (b) を守るため「今のフォーカスへ」にした(m2-plan 15.5)。計画の「他の VK(wtype など)」は、global が特権なので M2 では現れない。
    - 判定試験 (a)(b)(c)(設計書 §6.1、m2-plan 2.1 の 2)は `KC/app/ime/virtual_keyboard/tests.rs` の L2(fcitx5 5.1.22 のように振る舞う偽の IM)にある。

11. **IME の中継は純粋な `ime::Relay` と、互いを参照しない自前のシェルと、つなぎの `app::ime` にする**(設計書 §6.1、m2-plan 4.8)。
    - `ime::relay::Relay<C, S>` は Wayland の型を持たない。`handle(RelayEvent) -> RelayActions`。規則:
      - IM は seat に 1 つ。生きている間に来た 2 つ目は `unavailable` だけを受け、その要求、grab、popup は無視する。
      - text input は IM が生きている間、キーボードのフォーカスに従う(フォーカスのクライアントの全部に `enter`、フォーカスか IM が去ると `leave`、新しい IM で `enter`)。
      - text input の要求は `commit` まで溜め、commit の数が `done` の serial。enabled は `leave` をまたいで残す(Chromium は `enter` の前に enable する)。
      - IM は、最初の「フォーカスがあり enabled の text input」に対して active。その text input か surface が変わると deactivate と activate をそれぞれ `done` つきで送り、それより古い serial の IM の commit は捨てる。
      - 変化がなければ `done` を送らない。
      - 文字列は `ime::text` が検査する(4000 バイトまで、文字の境)。断った文字列は渡さない。
      - IM が去ると、preedit を出している text input に空の preedit と `done`、それから `leave`。
    - シェルはプロトコルだけを話す。`protocols::text_input_v3`(manager を v1 で全クライアントに。v1 の意味だけ)、`protocols::input_method_v2`(manager を v1 で `ClientCaps::INPUT_METHOD` のクライアントにだけ。popup の役割は同じ surface が何度でも取れる)、`protocols::virtual_keyboard`。シェルどうしは参照せず、`app::ime` がつなぐ(設計書の「protocols のモジュールは互いを参照しない」)。
    - text input はキーボードの持ち主の surface に従う(窓、popup の grab、layer の surface のどれでも)。lock 中は relay にフォーカス無しを渡す。
    - IME の popup は `ime::placement::place_ime_popup` で、テキストのカーソルのある出力の使える領域に置く。置いた出力に enter させ、その出力のスケールを告げる(input popup には configure がないので、buffer の前はカーソルの出力のスケール)。層は overlay の層の上(`SceneLayer::ImePopup`)。ポインタを受けるが、クリックでキーボードも IM も動かさない。
    - ログ: IME の文字列は書かない(`Text` の `Debug` は長さだけ)。キーの keysym と keycode もどのレベルでも書かない(m2-plan 3 の 40)。

12. **fcitx5 は kokeWM が特権つきで起動し、監督する**(`app::ime_service`、`app::supervisor`、`app::services`。m2-plan 3 の 35、3 の 36)。
    - `[ime] command`(既定 `["fcitx5"]`)を、監督するサービス `ServiceId::InputMethod`(`RestartMode::Eager`)として起動する。接続は自分専用の socketpair(`WAYLAND_SOCKET`)で、そのクライアントは `ClientCaps::{ORDINARY, INPUT_METHOD, VIRTUAL_KEYBOARD}` を持つ。起動は最後で、起動時につなぐ X のディスプレイを用意した後(X3 の D8 への注)。
    - 起動のたびに、セッションバスの `org.fcitx.Fcitx5` の持ち主を busctl の `NameHasOwner` と `GetConnectionUnixProcessID` で見る(サービスの起動を誘わない。2 つで 300 ms まで)。ほかの生きたプロセスが持っていれば起動せず、理由を出す。これは失敗に数えず、再起動を求められるまで止まったまま。`-r` は渡さない。
    - 再起動の順: プロセスグループに SIGTERM(5 秒で出なければ SIGKILL)→ プロセスの終わりと、その接続の departure の**両方**を待つ → 新しいものを起動。新しい IM が古い接続と会わないので、2 つ目の IM として断られない。
    - 失敗(0 でない終了、信号、プロセスが動いたままの接続の departure)の後は 0.5 / 1 / 2 / 4 秒で起動し直し、20 秒の内の 5 回目で諦める。0 での終了は起動し直さない。
    - 再起動を求めるのは `kokectl ime restart` と緊急の Mod+Ctrl+Shift+R。求めると失敗の数を消す(諦めた後も)。

13. **ネストのホストの入力は転送する**(m2-plan 12 章の決めること 1、2026-10-03 承認。ADR-013 決定 12 を閉じる)。
    - ホストの seat の事象は、決定 1 の `InputEvent` として同じ道を通る。ホストの keymap、modifiers、repeat_info は使わず、kokeWM の xkb で読む。
    - キーボードの `enter` は押しているキーつきの `KeyboardReset { held }`、`leave` は `KeyboardReset { held: [] }`。足りない press は普通の経路で押す(バインドが動きうる。wlroots の Wayland バックエンドと同じ)。
    - Mod は、ホストに `wl_seat` と keyboard-shortcuts-inhibit の manager があれば Super で、kokeWM の窓に inhibitor を求める。なければ Alt で、設定のバインドからホストの組(Alt+Tab、Alt+Escape、Alt+F4、Ctrl+Alt+BackSpace)を断る(`config::bindings`)。細部は ADR-013 の追記「M2」。

## 検討した代替案

- **Smithay の IME の State を使う**: 既存の IM に `unavailable` を送る、double-buffer しない、grab が 1 つの枠で popup の grab と共存しない、keymap を送り直さない、4000 バイトを検査しない、キーボードのない seat で panic する(設計書 §6.1、m2-plan 1.2)。
- **Smithay の VK を IM 専用で使い、判定に落ちたらソフトフォークで台帳に通す**(設計書 §6.1 の計画): キーのたびに VK の keymap がフォーカスへ行き、クライアントの keymap が揺れる。押したままのキーを IM が VK で返すと、別の源の press として飲まれる。フォークは ADR-002 の保守を増やす。自前の VK はプロトコル層だけで足り、台帳と同じ道を通せる。
- **保留を Smithay の filter の中に置く(`KeyRoute::Hold`)**: xkb は filter の前に進んでおり、後で流す `input_forward` は流す時点の修飾子を送るので、保留した Shift+a が "a" になる(m2-plan 1.2、8 章のリスク)。
- **KeyRouter がクライアントへ流した press も写して持つ**: Smithay の押下の集合と二重になり、ずれうる。
- **VK の keymap をクライアントに当てる**(m2-plan 13 章の A13 の (b)): 全クライアントの keymap が揺れる。**違う keymap の VK を断る**((a)): ユーザーの jp だけの使い方では起きない。seat の keymap で読み、違えば 1 回 WARN にした。
- **VK のキーを「seat がその keycode を押しているか」で分ける**(計画 3 の 4 の初め): fcitx5 は VK の release を物理の release の後で送るので、release の行き先を誤る(X3)。press のときに分け、VK ごとの台帳で release を同じ先へ送る形にした。
- **IM の死でクライアントに合成の release を送る**(X3 の sway の振る舞い): grab はクライアントでなく IM が持つ。クライアントの押下は Smithay が持つので、kokeWM は grab が取ったキーの release を IM の grab にだけ送る。
- **ネストのホストの入力を転送しない**(ADR-013 決定 12 の元の形): seat、フォーカス、grab、本物の fcitx5-skk を e2e で試せず、U3 で TTY と同じバインドを試せない。
- **ネストの Mod をいつも Alt にする**: ホストの組(Alt+Tab など)とぶつかる。ホストが inhibitor を受けるなら Super にした。

## 結果

- 良い点
  - 3 つの源の入力が 1 つの道を通り、試験の注入(L2 の `Fixture`、e2e の headless sway の仮想の装置)が本物と同じ経路を試す。
  - 本物の fcitx5-skk(5.1.23)の e2e が、`Nihongo` → `日本語`、IME 中のメニュー、`kokectl ime restart` の後、1000 × 10 キーの台帳、ログに keysym も keycode も出ないことを確かめた(m2-plan 15.6 の I7)。S6b の s6-ime を実機で回した(m2-plan 15.10)。
  - VK の判定試験 (a)(b)(c) と押しっぱなしの試験(I8)は、偽の IM の L2 で通る。
  - 緊急の組は配列、バインド、lock、IM、保留のどれにも取られない。
- 悪い点・影響
  - ポリシーのホストが callback のバインドに遅れると、入力が最大 50 ms 止まる。
  - VK の判定は、本物の fcitx5 では一部しか自動化していない。S6b の記録で補う。
  - wtype などの独自の keymap の VK は M2 では使えない(global が特権。wtype の keymap は M3)。
  - ポリシーは IM のキーを結べない。修飾子だけのバインドはない。
  - 緊急の組は keycode で見るので、どの配列でも同じ物理のキーで効く。表が断るのは us と jp の keysym と keycode だけなので、ほかの配列では、同じ物理のキーに結んだバインドは断られずに緊急の組に隠れる。lock 中も 5 つの組すべてが効く(P、I、R も)。
  - ネストでホストの `enter` の keys に足りない press を押すと、バインドが動きうる。
  - ネストの Mod は inhibitor の manager の有無で決め、inhibitor が実際に active になったかは見ない(active / inactive は debug のログだけ)。inhibitor を無視するホストでは Super の組がホストにも届く。
  - foot は、serial の合わない `done` を確定ごと捨てる(m2-plan 15.9)。一度に打つ e2e でだけ開く窓で、回避は入れていない。
- この ADR の範囲外
  - im-v1 のバックエンド(X3 で要らないと分かった)、wtype の keymap(M3)、security-context の下での shortcuts-inhibit(shortcuts-inhibit の global は隠せないので、sandbox のクライアントの inhibitor は有効にしない。M3 への申し送り)、xdg-dialog のモーダル、タッチ。

## 追記: M2 の Codex の見直し(2026-10-08)

M2 を main に入れる前の Codex の見直し(`docs/design/m2-codex-review.md`)の B4 の指摘のうち 4 つを直しの波 1 で、B4-02 と B8-01(lock とクライアントのカーソル)を波 2 で直した。決定は変えず、境の規則を足す。この ADR はマージのときに確定する。

1. **保留は lock の境をまたがない**(決定 4 に足す。B4-01)。
   - 保留の列は lock の状態を見ず、流す時点の文脈で dispatch する。そのため、lock 画面で打ったキー、クリック、VK のキーが unlock の後に desktop の窓へ、lock の前に打った入力が lock の surface へ行きえた(binding の答えを待つ 50 ms の窓に境が入ったとき。WhenLocked の callback のバインドで起きやすい)。
   - lock(`SessionLockHandler::lock`。desktop をまだ隠していないとき)と unlock(`LockState::unlock` の前)は、まず保留の列を、答えを待たずに順に流す(`app::input::let_held_go`)。入力は打った domain(desktop か lock)で届き、その中のバインドはそのときの文脈で動く。境の後の入力は、今までどおり答えを待つ間だけ保留する。
   - 「保留するのは `awaits_binding` のときだけ」は変えない。緊急の組(決定 6)は保留の前に処理するので触れない。
   - 別の形(desktop が隠れている間は保留しない)も正しいが、lock 中の WhenLocked の答えとの順を保つため、境ごとの明示の barrier をとった(実装の選び)。
2. **IM の commit の serial には上の端がある**(決定 11 の 4 つ目の規則に足す。B4-03)。
   - IM の commit は、serial が最後の (de)activation の後で、送った `done` の数を超えないとき(`fresh_from` から `dones` まで。serial は回る)だけ当てる。まだ送っていない `done` を数える commit は、溜めた要求ごと捨てる。input-method-v2 は、違う serial の commit では今の状態を変えるべきでない(should not)とする。
   - 決定 11 の許し(最後の (de)activation の後なら、`done` の数より古い serial も受ける。IM が surrounding text の `done` を受ける前に commit し直す競合のため)はそのまま。Codex の案(`done` の数と等しいときだけ)は打鍵を落とすのでとらなかった。今の IM は kokeWM が起動した fcitx5 だけで正しい serial を送るので、届くのは振る舞いを外した IM だけ。
3. **TTY のボタンもキーと同じく seat の数で訳す**(決定 1 の `backend::tty` の源に足す。B4-04)。
   - libinput のポインタのボタンは、seat の最初の press(seat button count が 1)と最後の release(0)だけを `InputEvent::PointerButton` にする。2 つの装置が同じボタンを押しても、press と release は 1 つずつ(libinput の文書、Weston、KWin と同じ)。前は 2 回目の press がクライアントへ行き、片方を離すと release が行って、移動、リサイズ、DnD の grab が早く終わった。
   - seat の数は input 0.10 の `PointerButtonEvent::seat_button_count()` を、kokeWM の中の trait(`SeatButtonCount`)で読む。Smithay の patch は足していない。ネストと試験の注入は、まとまった 1 つの事象が来るので変わらない。
4. **`KeyboardReset` の held は seat の press として流す**(決定 3 の「物理のキーをクライアントに離させるとき」と、決定 13 の `enter` に足す。B4-05)。
   - held のキーは、Smithay の押下の集合にあってもなくても、seat(Physical)の press として普通の経路で流す。VK がもう押しているキーは、事象なしで seat の持ち物にもなる(Smithay が源ごとに吸収する)。前は合成の集合を見て飛ばしたので、その後の VK の release で、物理で押したままのキーが上がった扱いになった。届くのはネストのホストの `enter` だけ(TTY は `held: []` だけを送る)。
5. **unlock の時に押しているキーは、lock の上で上げる**(決定 3 と決定 6 に lock の境の例外を足す。B4-02。ユーザーの決定、2026-10-08。直しの波 2)。
   - 前は、lock の surface でキーを押したまま unlock すると、そのキーが desktop の `wl_keyboard.enter` の keys に載り、本物の release も desktop へ行った(仕様の違反ではなく、Smithay と sway も同じ)。
   - unlock(`SessionLockHandler::unlock`)は、保留を流した後(上の 1)、`LockState::unlock` の前に、seat が押しているキーをすべて普通の release の道で上げる(`app::input::release_keys`。`KeyboardReset` と同じ `reset_keyboard` に空の held を渡す。台帳が取った press の release は今までどおり飲み込む)。lock の surface はその release を受け、desktop の `enter` の keys と修飾子は空。後で来る本物の release は何もしない。修飾子を押したまま unlock すると、押し直すまで上がった扱い。lock の surface がもうなければ、release はどこへも行かない。VK が押しているキーは上げない(決定 10)。
   - 試験: `app::lock::tests::a_key_held_at_the_unlock_goes_up_on_the_lock_surface_and_not_to_the_desktop`(Enter、左 Shift、lock の surface を先に壊した場合)。
6. **lock の間に描くクライアントのカーソルは、lock のクライアントのものだけ**(決定 6 の lock の規則に足す。B8-01。波 2)。
   - 前は、lock の前に普通のクライアントが置いた cursor surface が、lock の cover と lock の surface の上に描かれ続けた。Smithay がクライアントのカーソルを既定の形に戻すのは、ポインタがその surface を出るとき(leave)だけで、ポインタのフォーカスなしで `set_cursor` したクライアント(自分の DnD の source、xdg_popup の grab の下。Smithay は grab の始まりのクライアントの `set_cursor` を受ける)は、lock の始まりの `repoint` が None から None へ動いても leave を受けない。そのバッファは任意の大きさと中身で、lock 画面を覆うか偽装できた(確かな critical。普通のクライアントで起こせる)。
   - lock の始まり(`lock_began`)は、Smithay の leave と同じく、クライアントのカーソルの求めを既定の形に戻す(`cursor_requested(default_named)`。その時点で lock の surface はまだない)。lock の間に Smithay が `set_cursor` を受けるのは、ポインタのフォーカスか grab の始まりのクライアントだけで、どちらも lock のクライアントしかありえない。
   - 多層の守り: lock の間、`scene_cursor` は lock のクライアントの cursor surface だけを描き、ほかのクライアントの surface は既定の形にする(`app::lock` の `drawn_over_lock`。Z1 で Smithay の `set_cursor` の規則が変わっても閉じたまま)。
   - drag icon は境の違反ではない(lock の始まりが DnD を取り消し、lock の間に始められるのは lock のクライアント自身の drag だけ。ext-session-lock-v1 の「特権のある特別な surface」の範囲)。kokeWM 自身の描くもの(DebugOverlays の層。`--debug-*` のときだけ)も lock の前に描くが、クライアントの中身ではない。
   - 試験: `app::lock::tests` の `a_cursor_surface_a_drag_source_set_is_not_drawn_over_the_lock`、`a_cursor_surface_set_under_a_popup_grab_is_not_drawn_over_the_lock`、`a_drag_and_its_icon_end_when_the_screen_locks`、`only_the_lock_clients_cursor_surface_is_drawn_while_locked`。
7. **記録**: text-input-v3 の enabled を `leave` をまたいで残すこと(決定 11)は、XML の「leave の後は次の enter まで要求を無視する」からの意図した外れ(Chromium のため)。Codex はこれを欠陥に数えなかった。マージで確定するときに、決定 11 にこの外れを明記するかを照らす。

## 追記: M2 の完了の照合(2026-10-08)

マージの前に、決定 1–13 と上の Codex の見直しの追記を、`m2` の 96b6baf(直しの波 3 の後)のコードと照らした。決定とコードの食い違いはない。決定は変えない。

1. **行番号**: 1b4fe94 から動いた 3 つ(`KC/app/input.rs` の `hold_or_dispatch`、`reset_keyboard`、`run`)を、その場で 96b6baf の行(148、435、455)に直した。ほかの行番号(`KC/input/keys.rs`、`hold.rs`、`binding.rs`、`table.rs`、`emergency.rs`、`KC/app/popups.rs`)は 96b6baf でも同じ。
2. **Codex の見直しの追記の 7 を照らした**: 明記する。決定 11 の text input の規則のうち、次の 2 つは、text-input-v3 の XML の `leave` の「compositor must ignore requests from any text input instances until next enter event」からの意図した外れである(`ime::relay` の module doc。Chromium は `enter` の前に enable し、フォーカスが戻っても enable し直さない)。
   - text input の要求は、フォーカスのない間も受けて `commit` まで溜める(`Relay::text_input_request` は `enter` を見ない)。
   - enabled は `leave` をまたいで残す。
   - 決定 11 の文は変えない(上の 2 つは決定 11 のとおりで、外れをここに書くだけ)。
3. **Codex の見直しの追記の 1–6 の照合**: 保留の境(`app::lock` の `lock` と `unlock` が `input::let_held_go` を呼ぶ)、IM の commit の serial の上の端(`ime::relay` の `fresh_from` と `dones`)、TTY のボタンの seat の数(`backend::tty::input` の `SeatButtonCount`。input 0.10.0)、`KeyboardReset` の held(`reset_keyboard`)、unlock でのキーの上げ(`input::release_keys` が `LockState::unlock` の前)、lock の間のカーソル(`lock_began` の `cursor_requested(default_named)` と `drawn_over_lock`)は、どれも書いたとおり。挙げた試験はすべてある。

## 追記: M3-0 の Z1 の Smithay の上げ(2026-10-09)

Smithay を cf43a02 に上げた(ADR-002 の追記 M3-0 の Z1)。決定は変えない。背景の「Smithay 928d4a9 のキーボードの事実」のうち、変わったのは 1 つ。

1. **クライアントへの key と modifiers の順**: cf43a02 の Smithay(upstream の 5a7e248)は、キーボードのフォーカスに key を送ってから、そのキーが変えた modifiers を送る(928d4a9 は modifiers が先)。wlroots と同じ順。決定 8 の IM の grab には、kokeWM がもとから key の後に modifiers を送っている(filter の中で `send_grab_key` の後に `send_grab_modifiers`)ので、クライアントと grab が同じ順になった。修飾キーそのものの key は、その変化の modifiers より前に届く(L2 の `a_held_shift_a_lands_as_a_capital_at_the_new_focus` の期待を改めた)。`input_forward`(VK のキーを返す道)も同じ順。
2. ほかの事実は同じ: filter の答えは `Forward` と `Intercept(T)` で、xkb の状態は filter の前に進む。別の源が押しているキーは飲まれる(cf43a02 では `input` が `input_intercept` を通り、`input_intercept` も同じく飲む。kokeWM は `input_intercept` を使わない)。Smithay の VK は作り直された(7454d68。普通の入力装置として compositor に事象を渡す)が、kokeWM は自前の VK(決定 10)を使い、Smithay のものを使わない。IM と TI の変更(904d3bd、19c16d3)も同じく効かない。
3. IME(fcitx5 の SKK)、VK、キーボードの e2e と、lock の境の試験は、上げの後に通った。

## 追記: M3 の R4b(2026-10-10)

M2 の Codex の見直しの B6-04(`xdg_popup.grab` の serial を確かめない)と、m2-plan 15.4 の N3(`start_drag` の serial)を、M3 の R4b で直した(ユーザーの決定、2026-10-08。B6-UD4)。決定 9 に、grab を受ける条件を 1 つ足す。ほかの決定は変えない。

1. **popup の grab と drag は、そのクライアントが受けた最新の入力の事象の serial を求める**(決定 9 に足す。m2-plan 3 の 3 の A5 の「フォーカスを持つ窓だけ」(sway と同じ)に加える)。
   - クライアントごとの台帳(`app::client::user_serials::UserSerials`。`ClientState` の中)が、そのクライアントに届けた最新のボタンの press、キーの press、キーの release(Mutter と同じく release も受ける。GTK 4 はキーの release の serial で grab しうる)の serial を 1 つずつ持つ。記録するのは、届けた先がそのクライアントのときだけ: ボタンは Smithay のポインタのフォーカス、キーは router が `KeyRoute::Client` に送ったものと VK の `Forward` と `Source`(決定 10)を Smithay のキーボードのフォーカスへ。段 4 が IM に送るキーと router が飲むキーは記録しない。
   - `grab_popup` は、serial がその台帳のどれかでなければ popup を `popup_done` で断る(今のフォーカスと他の grab との衝突の検査は残す)。`dnd_requested` も、origin のクライアントの台帳になければ source を取り消す(Smithay の implicit grab の serial の検査と、押した所の origin の検査(B6-06)の後の守り。今の道では届かない)。**`dnd_requested` の確かめは CP-M3-1a の D2-3 で外した**(2026-10-10。下の追記。「今の道では届かない」は誤りだった)。
   - 時間の上限も implicit grab への結び付けも置かない。速いクリックは release が grab の要求より先に着き、Qt と KIO の drop のメニューは drag よりずっと前の最新の press で grab する(m2-plan 15.10 の S5 の dolphin)。シート全体の最新(Mutter の形)でなくクライアントごとなのも、drop のメニューのため。
   - 限界: 一度入力を受けたクライアントは自分の最新の serial を使い回せる。守るのは、入力を受けていないクライアントのでっち上げた serial と、他のクライアントの serial(数えて当てられる)。害はもともと、外を押すまで他のクライアントへ hover とスクロールが行かないことだけだった(B6-04 の仕分け)。
   - 試験: `app::popups::tests` の `a_grab_with_a_serial_the_client_never_got_is_dismissed`、`a_grab_with_another_clients_press_serial_is_dismissed`(どちらも直す前は赤)、`a_grab_with_a_key_press_serial_holds`、緑のままの既存の grab の試験(`keys_go_to_the_popup_that_grabs_them` など、離した後の press の serial)と `app::dnd::tests::the_menu_a_drop_opens_holds_its_grab`、N3 の `a_drag_on_another_clients_press_is_refused`。台帳そのものは `app::client::user_serials::tests`。
## 追記: M3 の R5(2026-10-10)— 打鍵の道具の VK の keymap

m3-plan 3 の 41 と 5 章の R5(wtype の keymap)。決定 10 の「VK の keymap は当てない。キーは seat の keymap で読む」を、IM の VK のまま残し、ほかのクライアントの VK に読み替えを足す。結果の「wtype などの独自の keymap の VK は M2 では使えない」を閉じる。

1. **VK の global を listen のソケットのクライアントにも見せる**(ADR-020 の追記 M3 の R5): `ClientCaps::ORDINARY` に `VIRTUAL_KEYBOARD` を足した。端末から起こした打鍵の道具が VK を作れる。sandbox のクライアントに見せないのは R4(security-context)。
2. **IM の VK は変えない**: `INPUT_METHOD` を持つクライアント(kokeWM が起こす fcitx5)の VK は、自分の keymap によらず seat の keymap で読み、違えば 1 回 WARN(決定 10 のまま)。どのクライアントのものかは `VirtualKeyboardHandler::new_virtual_keyboard(id, &Client)` で app が決める(プロトコル層は app を知らない)。判定試験 (a)(b)(c) は変えずに通る。
3. **ほかのクライアントの VK**(`app::ime::virtual_keyboard`、純粋な `input::own_keymap`)
   - keymap が seat のもの(か読めないか、compile できない)なら、IM の VK と同じく seat の keymap で読む(WARN はしない)。
   - 自分の keymap なら、press ごとに、その keycode の最初の layout の修飾なしの keysym 1 つを求め、seat の今の layout で修飾なしでその keysym だけを打つ最も小さい keycode に読み替える(読み替え)。読み替えたキーは同じ VK の源の `InputEvent::Key` として決定 10 の道(ルータの VK の台帳、保留の列)を通る。
   - 読み替えるキーがなければ(かな、大文字のように修飾の要るもの)、press のときに Smithay の `KeyboardHandle::inject_text_keysyms(&[keysym])` で打つ(一時の keymap): キーボードのフォーカスに、その keysym だけの keymap(修飾子 0)、press と release を送り、seat の keymap と修飾子を送り直す。seat の xkb の状態には触れない。その release は何もしない。
   - keysym のないキー(keymap の外、NoSymbol、複数の keysym)は何もしない。
   - release は、press のときの読み方の記録(VK ごと、keycode ごと)のとおりに送る。間に seat の keymap が変わっても、VK 自身の keymap が変わっても(自分のものから seat のものへ、seat のものから自分のものへ)、press と同じキーを離す(seat の keymap で読んだ press は記録がなく、そのまま離す)。VK が消えたら、読み替えた press は決定 10 のとおり離れる。
4. **やらないこと、限り**
   - VK の `modifiers` は IM のものと同じく取らない(打鍵の道具の修飾の指定は効かない)。修飾キーの keysym(Shift_L など)をキーとして押す使い方は、読み替えで seat の修飾キーになる。
   - 一時の keymap の打鍵は保留の列(決定の保留)を通らないので、ポリシーのバインドの答えを待つ間に来ると、待っている入力より先に届きうる。
   - 一時の keymap の打鍵のたびに、フォーカスのクライアントは keymap を 2 回受ける(その keysym のものと seat のもの)。読み替えたキーでは受けない。
   - 読み替えは修飾なしの段だけを見る。修飾の要る keysym(大文字、記号)は一時の keymap で打つ。
5. **試験**(L2。`app/ime/virtual_keyboard/own_keymap_tests.rs`): `an_ordinary_client_sees_the_virtual_keyboard_manager`、`a_keysym_the_seat_types_is_read_as_the_seats_key`(keymap を送らない)、`a_keysym_the_seat_lacks_is_typed_under_a_keymap_of_its_own`(かなと大文字で keymap が 2 回、後は seat のもの)、`a_release_goes_where_its_press_was_read`(de に替えても離すのは押したキー、VK が消えれば離れる)、`a_release_follows_its_press_across_a_keymap_change`(VK の keymap が press と release の間に替わっても、押したキーが離れる)、`a_virtual_keyboard_with_the_seats_keymap_types_its_keys`、`a_key_without_a_keysym_types_nothing`、`the_input_methods_virtual_keyboard_is_not_read_by_its_keymap`。L0 は `input::own_keymap` の単体。前の `only_the_privileged_client_sees_the_virtual_keyboard_manager` は 1 で外した。実機は S7 の s7-wtype(ユーザーが打つ)。

## 追記: CP-M3-1a の D2-3(2026-10-10)

CP-M3-1a の Codex の見直しの D2-3(major、確か)を直した。R4b の追記の 1 の `dnd_requested` の確かめを外す。決定 9 と popup の grab の確かめは変えない。

1. **何が起きたか**: Smithay の `DefaultGrab` は最初の押下 A で `ClickGrab` を置き、grab の serial は A のまま、すべてのボタンを離すまで続く(`has_grab(A)` は真のまま)。kokeWM の台帳(`UserSerials`)は押下のたびに種類ごとの最新を書き換えるので、左を押したまま右を押す(B)と、A は台帳から消える。`start_drag(A)` は Smithay の serial の検査も origin の検査も通るのに、台帳の確かめで取り消された。R4b の判断(J-252)の前提「serial はいつも押した者の最新の押下」は、2 つ目のボタンで崩れる。
2. **外した理由**: 他のクライアントの serial と、でっち上げた serial は、Smithay の `has_grab`(grab の serial そのもの)と origin の検査(押した surface か、その subsurface の親。B6-06)がすでに断る。台帳の確かめが新たに断るのは、正しい drag だけだった。popup の grab(`popups.rs` の `grab_popup`)は implicit grab に結ばない(速いクリックの release の後、drop のメニュー)ので、台帳の確かめを残す。
3. **試験**: L2 の `app::dnd::tests::a_drag_on_the_first_press_survives_a_second_button`(左 A、右 B、`start_drag(A)` で drag が始まり、落とせる。直す前は赤。`target/m3/cp1a-fix/red/D2-3/`)。N3 の `a_drag_on_another_clients_press_is_refused` と B6-06 の `a_drag_from_another_window_of_the_presser_is_refused` は緑のまま。判断の記録は `docs/design/judgment-log.md` の J-366(J-252 を置き換える)。

## 追記: M3 の R4(2026-10-10)— sandbox のクライアントの shortcuts の inhibitor

M2 の申し送り(上の「M2 でやらないこと」の security-context の下での shortcuts-inhibit)を閉じた。`app::input::shortcuts` は、security-context のクライアント(`app::security_context`。ADR-020 の追記 M3 の R4)の inhibitor を作られても有効にせず(INFO)、緊急の Mod+Ctrl+Shift+Escape の切り替えでも有効にしない。そのクライアントの窓がキーボードを持っても、kokeWM のバインドがキーを取る。global は Smithay の `KeyboardShortcutsInhibitState` で filter がなく、sandbox のクライアントにも見える(隠せない)。sway は global を隠すが、kokeWM は有効にしないことで同じ結果にした。L2 は `KC/app/security_context/tests.rs` の `a_sandboxed_clients_shortcuts_inhibitor_is_never_active`。

## 追記: M4 の波 2 の N5(2026-10-10)— 概観のモードの鍵の持ち主

M4 の概観のモード(expo、cube、switcher、fast-switcher。ADR-027 決定 9)が開いている間の鍵の持ち主を、鍵の振り分けの段 1b として足した(`input::keys`。`RouteContext::overview`)。

1. **順**: 1 緊急の組 → 1b 概観のモード(lock でないとき)→ 2 バインド → 4 IM の grab → 5 クライアント。モードが開いている間、緊急の組のほかの press はすべてモードへ行き(`KeyRoute::Overview`)、台帳に取った press として入り、その release は飲む(モードが閉じた後でも)。モードを開いたバインドの press は段 2 が取っているので、その release も飲む(クライアントに送らない)。
2. **クライアントが持っていたキーの release**: モードの間、キーボードのフォーカスは誰にもない(フォーカスの規則。ADR-027 の追記 M4 の波 2 の 13)。モードの前にクライアントへ流した press の release は、今までどおりクライアントの道(`Client`)を通り、誰にも届かないが、seat はそのキーをクライアントの押したキーとして忘れる(閉じた後の enter が離したキーを押したままと言わない)。app はその release をモードにも知らせる(switcher の修飾キーを離す)。
   - 改め(2026-10-15、CP-M4-4 の R3-1): **モードが鍵を持つ間(lock でないとき)の release は、press を誰が取ったかによらず、どれもモードに知らせる**。release の届け先(クライアント、IM の grab、飲む)は今までのまま。前はクライアントの道の release だけを知らせていたので、IM の grab が Alt の press を取ったとき(fcitx5 のテキスト入力の中の Alt+Tab。モードが開くとフォーカスが離れ、IM の解放 `im_released` で release は飲む側になる)と、Alt を片方の Alt キーからもう片方へ渡したとき(後の Alt の press はモードが取る)に、Alt を離しても switcher と fast-switcher が開いたまま残り、次のキーが選んで飲まれていた。expo と cube は release を見ず、switcher は修飾キーが残る間の release を見ないので、ほかは変わらない。L2 は `KC/app/overview/switcher_tests.rs` の `letting_go_of_an_alt_the_input_method_took_chooses_in_the_switcher`、`..._in_the_fast_switcher`、`alt_handed_to_the_other_alt_key_holds_the_switcher_until_it_goes_up`。
3. **バインド**: モードの間はどのバインドも効かず(`RouteContext::allows` が偽)、押し続けたリピートも止まる。keyboard-shortcuts-inhibit の間は、モードを開くバインドもほかのバインドと同じく効かない(段 2 のフラグのまま)。
4. **lock**: lock はモードを lock の絵より先に終わらせ(`app::overview`)、段 1b は lock の間は効かない。IM の grab の取った press の release は今までどおり IM へ。
5. **モード自身のキー**: Escape とモードを開いたバインド(`input::table::matches` で照らす)がモードを閉じる。ほかのキーの意味はモードの中身(E9 から)が持つ。
6. **閉じる途中で返す鍵盤**(2026-11-26、judgment-log 142 章の S2。M8 の普段使い、Flip-3D の K1。決定と 1–5 は変えない): 宣言のモードのうち窓の源で動きの後に閉じるもの(`AfterMotion`、`AfterMotionAndAnswer`)は、閉じる動きの間に鍵盤をクライアントへ返す(取り消しはすぐ、選びはポリシーの答えのとき。注(2026-12-12、judgment-log 151 章の CP3 の段 N。W8-R2#7): `AfterMotion` で閉じる動きが答えより先に終われば、その終わり(`Out::GiveInputBack`)に、その時フォーカスのある窓へ返す。選びの後に打ったキーはどちらでも答えを待つ。SDK の `OverviewClosing.AfterMotion` の doc も同じ)。段 1b(`RouteContext::overview`)と `keyboard_owner` は鍵盤を持つ間だけモードのもの(`State::mode_owns_keyboard`)で、返した後は段 2 のバインドも効く(同じモードのバインドは同じ開きを戻し、ほかのモードのバインドは閉じるを終えて開く)。ポインタは閉じ終わるまでモードのもの(`mode_owns_pointer`)。返した後のクライアントへの enter はクライアントへ流した press だけを押したままと言い、モードが取った press(閉じる間の Shift など)の release は今までどおり飲み、その修飾キーの変わりは鍵盤を持つクライアントに知らせる(1 と 2 のまま。L2 の `shift_held_across_the_release_is_let_go_in_the_client`)。切り替えと概観の窓の選びの答えを待つ間は、バインドの答えと同じく入力を保留に積み、答えの後に順に流す(`State::input_waits`。M2 の保留の規則のまま、緊急の組だけが先)。

## 追記: M5a の始めの Smithay の上げ(2026-10-15)

Smithay を 8a27023 に上げた(ADR-002 の追記「M5a の始めの上げ」)。決定は変えない。cf43a02..8a27023 の 12 コミットは入力の道で、この ADR の事実に効くのは 1 つ。

1. **seat にない能力の `get_*` は protocol の誤り**(upstream の 6bc53e3): kokeWM の seat はキーボードとポインタだけを持つ(`app::seat`)ので、タッチを見ずに `get_touch` を呼ぶクライアントは `missing_capability` で切られる(cf43a02 は動かない object を作った)。wlroots(日常の Wayfire)も同じ。L2 の `app::input::tests::a_touch_asked_of_the_seat_without_touch_is_a_protocol_error`。
2. 効かないもの: Smithay の IM の keyboard grab への keymap の更新(8a27023)、grab を越える VK の送り(9786228)、Smithay の VK が破棄で modifiers を戻さないこと(553eaf9)。kokeWM は IM の grab(決定 8)と VK(決定 10)を自前で持ち、VK のキーは IM の grab に行かず、VK の keymap を seat に当てず(R5 の追記)、VK の `modifiers` の要求を取らない。grab の間に seat の keymap が変わるのは設定の読み直しだけで、kokeWM はそれを grab にも送る。filter、`input_forward`、`input_from_source`、`KeyboardSource::Auxiliary` の振る舞いは同じ(d207910 の `with_grab` の書き直しと 138ddbb の原子の型は振る舞いを変えない)。
3. IME(fcitx5 の SKK)、VK、キーボードの e2e は、上げの後の作業木で回した(ADR-002 の追記の 7)。

## 参照

- [M2 実装計画](../design/m2-plan.md)(1.2、1.3、1.4、3 の 1–8、3 の 15、3 の 16、3 の 35、3 の 36、3 の 40、4.2、4.8、4.10、10 章、12 章の決めること 1、13 章、14.4、15.1–15.10 の A1、A2、A5、A9、B5、W2、D5、I1–I8 の注)
- [設計書 §5.1 `ime`、§6.1 IME](../design/architecture-proposal.md)
- [docs/research/evidence/m2-x1/](../research/evidence/m2-x1/)(e2e の入力の注入)、[docs/research/evidence/m2-x3/](../research/evidence/m2-x3/)(fcitx5 の im-v2)、[docs/research/evidence/m2-s6/](../research/evidence/m2-s6/)(S6b の s6-ime)
- コード: `KC/input/`(`keys.rs`、`keys/virtual_keys.rs`、`hold.rs`、`binding.rs`、`table.rs`、`emergency.rs`、`repeat.rs`、`exit.rs`)、`KC/app/input.rs`、`KC/app/focus.rs`、`KC/app/seat.rs`、`KC/app/popups.rs`、`KC/app/ime.rs` と `KC/app/ime/`、`KC/app/ime_service.rs`、`KC/ime/`、`KC/protocols/`、`KC/config/bindings.rs`、`KC/backend/nested/host_input.rs`
- ADR-002(Smithay の追従)、ADR-013(ネストした Wayland バックエンド。追記「M2」)、ADR-018(ポリシーの契約。バインドの宣言と期限)
