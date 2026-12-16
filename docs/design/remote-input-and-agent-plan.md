<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# 遠隔入力(wayvnc)と Agent の Computer Use の計画(M9 の候補)

- 状態: 計画の候補(2026-12-10)。まだ何も決めていない。ユーザーの頼み(judgment-log 150 章の J-12543)を、読むだけの調べ(`target/m8/answers-1210/scope.md`。`main` = `m8` = 1601fa82 を読んだ。ビルド、試験、kokeWM の実行、ネットは使っていない)から書いた(J-12561)。4 章の問いの答えの後に、段の計画と ADR にする。2026-12-12 に誤りを直した(judgment-log 151 章の CP3 の段 N、Codex の見直しの U1210#11): headless の入力と出力の変え(1 章と 2.1 節の表)、P1-3 の Smithay の patch の番号、RemoteDesktop の置き場(6 章)。決めないことは変えない。
- 略: `KC` = `crates/kokewm-core/src`、`SU` = `third_party/smithay`。規模はどれも推論。

## 0. 目的

ユーザーの頼み(2026-12-10):

- 「wayvncに向けたVirtual Pointer protocolなどの実装」
- 「AgentによるComputer Useが可能になるような、キャプチャ、操作API(仮想マウスはウィンドウごとに何個でも増やせるべき)」

2 つ目の括弧の中は求め(決まり)で、問いではない: 1 つの窓に仮想マウスをいくつでも作れること。それらがどう動き合うか(同時か順か)だけを 4 章の Q2 で問う。

2 つの目標に分ける。

- **P1**: wayvnc と同じことができる(遠隔のデスクトップを見て、操作する)。
- **P2**: Agent(プログラム)が、窓の一覧を取り、窓ごとの画像を見て、窓ごとの仮想マウスとキーで操作できる API。

## 1. 今あるもの

| もの | 今 | 根拠 |
|---|---|---|
| `wl_seat` | `seat0` の 1 つだけ(pointer と keyboard) | `KC/app/seat.rs`、`crates/kokewm-core/tests/globals.rs` |
| `zwp_virtual_keyboard_manager_v1` v1 | 自前の実装。`ORDINARY` の全クライアントに出す(承認待ちの J-339) | `KC/protocols/virtual_keyboard.rs`、`KC/app/ime.rs`、`KC/app/client/caps.rs` |
| `zwlr_virtual_pointer_manager_v1` | **ない**(J-1101、ADR-002 の追記の「virtual pointer の global は出していない」)。実装は Smithay の写しにある(v2) | `SU/src/wayland/virtual_pointer/` |
| `ext_transient_seat_manager_v1` | **ない**。Smithay にもない(wayland-protocols の staging に XML とバインディングがある) | — |
| ext-image-copy-capture(出力、toplevel、カーソルのセッション) | ある(`CAPTURE`)。セッションはクライアントごとに 64、全体で 1024(J-11391) | `KC/app/capture.rs`、ADR-010 |
| `zwlr_screencopy_manager_v1` | ない(ADR-010 決定 19: 要るなら M7+) | ADR-010 |
| ext-foreign-toplevel-list、wlr-foreign-toplevel、wlr-output-management、output-power、data-control(wlr と ext) | ある | ADR-030 |
| IPC(koke-ipc、kokectl) | 同じ uid だけ(`SO_PEERCRED`)。窓の一覧(id は ext-foreign-toplevel の identifier と同じ。題は渡さない)、活性、閉じる、ワークスペース、購読、窓の撮り(`kokectl screenshot window`)。**入力を入れる要求はない** | ADR-020、`crates/koke-ipc/src/request.rs` |
| RemoteDesktop、libei | ない。RemoteDesktop のセッションの id には NotSupported。Smithay に libei の backend はあるが有効にしていない | ADR-024、`crates/koke-dbus/src/mutter/screen_cast.rs` |
| testkit の injector | `zwlr_virtual_pointer_v1` と仮想キーボードのクライアントの側(e2e で headless の sway に入れるため、守りの `connect` を通す) | `testkit/host_input/injector.rs`、ADR-013 |
| headless(`--backend headless`) | ある。出力の名は `HEADLESS-n`。物理の入力の装置はない。仮想キーボードのキーは、ほかの形と同じ 1 つの入力の道を通る(バインドは取らない: 2.2 節の 2)。仮想ポインタはない(J-1101)。出力は `--outputs` が作ったままで、構成も power も変えない(kokectl の出力の変えと power、output-management の `test` と `apply` は `Unsupported`。output-power の求めは `failed`: `KC/app/power.rs`)。(2026-12-12 に直した、U1210#11: 前は「入力の道はない」と書いていた) | `KC/app/cli.rs`、`KC/app/headless.rs`、`KC/app/headless/ipc.rs` |

`ClientCaps` は u16 で 13 ビットを使い、残りは 3 ビット(`KC/app/client/caps.rs`)。sandbox(security-context)のクライアントは何も持たない。

## 2. P1: wayvnc と同じことができるようにする

### 2.1 wayvnc が要るもの

wayvnc の binary の文字列と man ページから読んだ(版は調べの記録)。

| interface | 使い道 | 必須か | kokeWM |
|---|---|---|---|
| `zwlr_virtual_pointer_manager_v1`(v2 の `create_virtual_pointer_with_output`) | 入力 | 必須。`-d`(入力なし)なら要らない | **ない** |
| `zwp_virtual_keyboard_manager_v1` | 入力 | 必須。`-d` なら要らない | ある |
| ext-image-copy-capture と出力の source | 画面 | screencopy とどちらか一方が必須 | ある |
| `zwlr_screencopy_manager_v1` | 画面 | 上と同じ。ext があれば要らない見込み(**未確認**) | ない |
| toplevel の source(`-T`)、カーソルのセッション、output-power、output-management(`HEADLESS-*` の大きさ)、data-control | 任意 | 任意 | ある。ただし `HEADLESS-*` の大きさは変えられない: headless は output-management の `test` と `apply` を `Unsupported` で断り(`KC/app/headless/ipc.rs`)、どの形でも custom mode は断る(`KC/app/output_change.rs` の `HeadMode::Custom`)。変えるにはその実装が要る(2026-12-12 に直した、U1210#11: 前は「custom mode は未確認」と書いていた) |
| `ext_transient_seat_manager_v1`(`-t`: VNC のクライアントごとに seat) | 任意 | 任意 | **ない** |

閲覧だけなら、今でも `wayvnc -d` で動く見込み(推論。1 回走らせて確かめる)。

### 2.2 global のほかに埋める穴

1. **keymap**: 仮想キーボードの keymap が seat のものと文字列で違うと、kokeWM は 1 段目の keysym だけで seat のキーへ読み替え、修飾子の要求は捨てる(`KC/app/ime/virtual_keyboard.rs`、`KC/input/own_keymap.rs`)。wayvnc の keymap が seat の配列と違うと、Shift の要る記号がずれうる(推論。wayvnc の側の動きは未確認)。第 1 案は、wayvnc に seat と同じ配列を渡す(`wayvnc -k <配列>`)と文書に書くこと。
2. **バインドと IME**: 仮想キーボードのキーはバインドを取らず、IM の grab にも行かない(`KC/app/input.rs`)。VNC の向こうでは Super の組や Alt+Tab が効かず、fcitx5 の変換もない。非常用の組は物理のキーだけのまま残す(ADR-017)。
3. **ボタン**: Smithay は仮想ポインタごとに押したボタンを覚え、壊れたときに離す。kokeWM のボタンの台帳は 1 本の `Vec` なので(`KC/app/input/pointer.rs`)、VNC の release がユーザーの押したままのボタンを終わらせ、逆も起きる。源ごとに数える(TTY の B4-04 と同じ形。ADR-017)。
4. **アイドル**: 仮想キーボードのキーは活動に数えない(`KC/app/idle.rs`)。ポインタの事象には源の欄がなく、全部数える(`KC/input/mod.rs`)。VNC で打つだけだと DPMS が切れ、wayvnc も取り込みを止める。
5. **出力を指定しない絶対座標の動き**: Smithay は座標を 0..1 に揃える。kokeWM の `PointerMotionAbsolute` は `OutputId` を要るので、全出力のレイアウトへ写す道が要る。
6. **信頼の境**: 仮想ポインタを `ORDINARY` に入れるのは、仮想キーボード(J-339。承認待ち)と同じ問いで、J-064(キャプチャの信頼の境は sandbox。ユーザーの決め)を入力の注入へ広げる。別の案は、kokeWM が `Socket(caps)` で起こしたサービスにだけ渡すこと(ADR-020。fcitx5 と同じ形)。
7. **キャプチャ中の印**: scanout にだけ出る(J-405)。VNC の画面には映らない。

### 2.3 段

- **P1-0(小)**: 入れ子の kokeWM に対して `wayvnc -d -L debug` を 1 回走らせ、ext と screencopy のどちらを使うかを確かめる(ユーザーのセッションでは走らせない)。
- **P1-1(中)**: `VIRTUAL_POINTER` の cap と Smithay の global(`zwlr_virtual_pointer_manager_v1`)を足す。合わせて、`InputEvent` への訳し、ボタンを源ごとに数える台帳、レイアウト全体への絶対座標、testkit の試験のクライアント(injector を元にできる見込み)。
- **P1-2(小〜中)**: 遠隔の仮想キーボードのバインド、活動、keymap を決め(Q11)、`docs/daily-use.md` に wayvnc の使い方を書く。
- **P1-3(大)**: seat を複数持てる土台(3.4 節の直しと Smithay の新しい patch。番号は 24 から(22 と 23 は judgment-log 151 章の直しの波が使った)で、入れるときにユーザーの承認が要る: ADR-002 決定 4、6 章)と、自前の `ext_transient_seat_manager_v1`(`ext-transient-seat-v1`)。ロックでは全部の seat をロックの surface へ向ける。
- **P1-4(任意)**: wlr-screencopy(P1-0 で要ると分かったときだけ)。RemoteDesktop の portal と libei は別の話。

## 3. P2: Agent の Computer Use の API

### 3.1 目標

- 窓の一覧
- 窓ごとの画像
- 窓ごとに仮想ポインタを**いくつでも**(位置と押したボタンを持つ)と、キーと文字の入力
- 実のポインタを動かさない、フォーカスを奪わない、窓を上げない(頼みの言葉にはないので Q3 で問う)
- 安全の仕組み

### 3.2 届け方の案

**A. 仮想ポインタ 1 つに Agent の seat を 1 つ**(合成器が作る Smithay の `Seat`。pointer と keyboard を持つ)

- Smithay の `PointerHandle::motion` は、フォーカスの surface と位置を呼び手が渡す。窓の木(subsurface と popup)の中だけを当たり判定し、窓の幾何に対する座標で届けられる。隠れた窓や、ほかのワークスペースの窓にも届けられる(推論)。
- seat ごとにフォーカス、popup の grab、クリップボード、keymap が分かれる。
- 欠点: クライアントが複数の seat に対応している必要がある(未確認)。kokeWM の改修が大きい(3.4 節)。

**B. seat0 を借りる**

- seat が 1 つにしか対応しないクライアント向けの道。そのクライアントに実のポインタが乗っていない間だけ、enter、動き、ボタン、leave を一続きの取引として送る。
- 同じクライアントの中で同時に複数のポインタは使えず、順に並べる。ユーザーの実のポインタと当たったら、待つか断る。

**C. Agent 専用の headless の kokeWM**

- `--backend headless` の中で、seat0 と仮想ポインタ、仮想キーボード、ext のキャプチャを使う。seat を増やす必要がなく、隔離が強い。
- ただし、ユーザーの窓は操作できない。

勧め(Q1): 安い入口として C を先に用意し(P1-1 だけで成り立つ)、A を本体、B を逃げ道にする。

### 3.3 kokeWM の中の形(単一の責務、境は trait)

- **`input::agent`(純粋)**: `AgentPointerId`、窓に対する位置と押したボタン、寿命、A と B のどちらの道で届けるかの模型と仲裁。L0 で試す。
- **`app::agent`**: seat の台帳、窓の木の中の当たり判定、`PointerHandle` の `motion`、`button`、`axis`、`frame` への受け渡し。キーボードは seat ごとの `KeyboardHandle` と Agent 自身の keymap で、Unicode の keysym を打つ(seat0 の keymap を差し替える `inject_text_keysyms` を使わない)。
- **既存の `pointer::button` は通さない**: 最初の押しで `focus_and_raise` を呼び、デコレーション、概観、pick、移動とリサイズ、xdg-activation の serial にも触れるため。
- **面は IPC を先にする**: koke-ipc に `AgentPointerCreate{window}`、`AgentPointerMove`、`AgentPointerButton`、`AgentPointerAxis`、`AgentKey`、`AgentType{text}`、`AgentPointerDestroy` を足し、kokectl に `agent …` を足す。MCP はこれを包む。kokeWM 独自の Wayland プロトコルは今ない(`proto/` はポリシーの protobuf だけ)。作るなら初めての前例になる。
- **座標は 1 つの空間**: 窓の幾何の論理 px。キャプチャの答えは、スケールと、画像の中の幾何の原点を返す。
- (推論。調べ `scope.md` にはない、この文書の書き手の考えで、決めていない)窓ごとのポインタの数に上限を置くなら、正当な使い方を断らない大きさの、資源を守るための上限にする(fd の圧の前歴: 5 章)。置くかどうかはユーザーに聞く。いくつでも作れることは求めのまま。

### 3.4 Wayland のクライアントからの見え方と、seat の制限

- **seat ごとに分かれるもの**: `wl_pointer` と `wl_keyboard`、`xdg_popup.grab(seat, serial)`、`wl_data_device`(クリップボード)、text-input、cursor-shape と pointer-constraints の device、image-copy のカーソルのセッション(今は `wl_pointer` を捨てている)。
- **Smithay の制限**: `wl_seat` の global に can_view の絞りがなく、Agent の seat が全クライアントに見える。`SeatState.seats` を外す API がない。global は `Seat::global()` と `remove_global` で消せる。そのため Smithay の patch が要る(ADR-002 決定 4 の承認。upstream には出さない: 6 章)。
- **kokeWM の「seat は 1 つ」の前提**: `SeatHandler` は seat を見ずに text input のフォーカスとカーソルを変える(2 つ目の seat の前に直す)。自前の 3 つのプロトコル(text-input-v3、input-method-v2、virtual-keyboard)に「kokeWM has one seat」とある。キーボードの持ち主は `focus::effective` の 1 つ(ADR-017)。popup の grab の扱い、クライアントごとの user serial の台帳(seat ごとにする)。`seat.pointer` と `seat.keyboard` への参照は試験を除いて 18 ファイルに 64 か所。
- **未確認**: GTK と Qt の複数の seat への対応、Chromium と Electron(seat を 1 つしか使わないと思われる)、xwayland-satellite の振る舞い。

### 3.5 フォーカスと IME

- Agent の seat のフォーカスは、ポリシーの `wm::Focus` とは別にする。窓は xdg の activated にならない。activated でない窓がキーをどう扱うかはアプリによる(未確認)。
- Agent の操作から開いた窓の xdg-activation を、フォーカスに通さない規則が要る。
- IM は seat に 1 つ(ADR-017)で、text-input も seat が 1 つの前提。Agent の seat は fcitx5 を通らず、日本語は Unicode の keysym で打つ。text-input-v3 の commit で入れる道は後回し(Q8)。

### 3.6 キャプチャ

- 今: ext の toplevel のキャプチャはオフスクリーンで描き、見えていない窓でもキャプチャの間隔で進む。カーソルは映らない。窓の幾何の外へはみ出した popup は切る(メニューが欠ける)。`kokectl screenshot window` は枠と影を含み、見えていない窓は断る。
- Agent に要るもの: popup を含める、座標のメタデータ、隠れた窓、題を出すかどうか(Q5、Q6、Q7)。

### 3.7 安全

- 今の境: IPC は同じ uid(ADR-020)、Wayland は `ORDINARY`、sandbox は何も持たない、J-064。
- 案: 設定で明示して有効にする(既定は無効)。ロック中は断る。portal のダイアログ(`PORTAL_DIALOG`)、polkit、kokeWM 自身の UI は操作の外に置く。操作中の窓に印を付ける(共有中の窓の Captured の見た目に倣う)。仮想ポインタの影のカーソルも描く。物理のキーだけで効く取り消しを用意する(非常用の組の道。ADR-017)。INFO の行と `kokectl debug` で見えるようにする。

### 3.8 段

- **P2-0(小)**: headless の Agent のデスクトップ(C 案)。P1-1 だけで成り立つ。
- **P2-1(大)**: Agent の seat、IPC、kokectl の `agent`、キャプチャの拡張、安全の仕組み。P1-3 の上に作る。
- **P2-2(中)**: seat が 1 つにしか対応しないクライアント向けの B の道(seat0 を借りる)。
- **P2-3(小)**: MCP の包みと文書。要れば独自のプロトコル。

## 4. 開いた問い(ユーザーに聞くもの。どれも決めていない)

- **Q1 届け方**: A(seat を増やす)、B(seat0 を借りる)、C(headless)のどれにするか。勧め: C を先に用意し、A を本体、B を逃げ道にする。
- **Q2 同じ窓の複数のポインタがどう動き合うか**(いくつでも作れることは求め): 同時に動かす(複数の seat に対応したクライアントだけ)か、順に並べるか。
- **Q3 フォーカス**: Agent のクリックで窓にフォーカスを渡したり上げたりするか。勧め: しない。
- **Q4 誰が使えるか**: 同じ uid の IPC に設定の有効化を足すか、窓ごとの許しにするか。
- **Q5 題**: Agent に窓の題を渡すか(今の IPC は渡さない)。
- **Q6 Agent 用の画像**: 幾何だけにするか。popup を含めるか。スケールを 1 に固定するか。
- **Q7 隠れた窓**: 最小化した窓や、ほかのワークスペースの窓も操作できるようにするか。
- **Q8 文字の入力**: keysym で打つか、text-input-v3 の commit で入れるか。
- **Q9 Agent のクリップボード**: ユーザーのものから分けるか。
- **Q10 VNC の仮想ポインタを誰に見せるか**: `ORDINARY` に入れるか(J-339 と一緒に決める)、kokeWM が起こしたサービスだけにするか。
- **Q11 VNC の仮想キーボード**: バインドを効かせるか。活動に数えるか。

## 5. 危ういところ

- **Smithay**: seat に絞りがなく、外す API もない。seat の global が消えたときに落ちるクライアントの恐れがあり、seat を使い回して和らげる。
- **クライアントの複数の seat への対応**: 未確認。
- **activated でない窓のキーの扱い**: アプリによって違う。
- **IME**: Agent の seat も VNC の仮想キーボードも fcitx5 を通らない。
- **popup の grab の seat ごとの扱い**。
- **fd の圧**: seat ごとの `wl_keyboard` が keymap の fd を送る(`app::fd_limit`、`app::fd_pressure` があるほどの前歴がある所。judgment-log の 145 章と 150 章の J-12542)。
- **ロック**: VNC の seat は通し、Agent の seat は断る。
- **影のカーソルの描画**: M8 のカーソルの道と重なる。
- **ポリシーの契約**: Agent の状態を World に足すなら段の凍結に当たる。kokeWM 自身が描く印にすれば契約を変えずに済む。

## 6. ほかの決めとの関わり

- **J-339**(`VIRTUAL_KEYBOARD` を `ORDINARY` に。承認待ち)と **J-064**(キャプチャの信頼の境は sandbox。ユーザーの決め): Q10 は同じ問い。仮想ポインタを `ORDINARY` に入れるなら、入力の注入へ境を広げるユーザーの決めが要る。
- **ADR-017**(入力とキーの持ち主): seat を増やすなら、キーボードの持ち主、IM、非常用の組、ボタンの台帳の決めに追記が要る。
- **ADR-020**(プロセス、設定、IPC): 同じ uid の IPC に入力の要求を足すのは、今の「入力を入れる要求はない」を変える。`Socket(caps)` で起こすサービスの形。
- **ADR-010**(キャプチャ): popup を含める撮り、隠れた窓、座標のメタデータの追記。
- **ADR-002 決定 4**: seat の絞りと外しの Smithay の新しい patch はユーザーの承認が要る。upstream には出さないので(2026-12-10 のユーザーの答え: judgment-log 150 章の J-12538、ADR-002 の追記「upstream へは出さない」)、ローカルの patch のまま残る。
- **`scripts/check-forbidden.sh` の決まり**: 試験が入力を入れるのは e2e のハーネスの headless の host だけ(testkit の守り)。Wayland の仮想ポインタを合成器が出すのはこの決まりの外の製品の働きだが、試験とスクリプトはユーザーのセッションへ入力を入れない(P1-0 も入れ子の kokeWM で回す)。
- **ADR-024**(portal と D-Bus の面): RemoteDesktop は NotSupported のまま。決めるならこの計画の段の外の別の決め(P1-4 は wlr-screencopy で、本文のとおり RemoteDesktop の portal と libei は別の話)。(2026-12-12 に直した、U1210#11: 前は「P1-4 で別に決める」と書いていた)
- **置き場**: M9 の候補(`docs/design/m8-plan.md` の 9 章、`docs/design/architecture-proposal.md` の 8 章の M7+ の行から指す)。今の計画に M9 の文書はない。
