# ADR-022: ポリシーの契約 v2

- ステータス: 一部置き換え済み(決定 8 の 2 文 → ADR-032 決定 2、2026-11-20)。ほかは承認済み(2026-11-20、M7 のマージ。handshake、段 2、段 3、段 4。ユーザーの答え「全部おすすめで」(`docs/design/m7-merge-questions.md` の Q2 の (a)。judgment-log 121.10 の J-8260)で、M3(handshake と版の範囲、SDK の公開 API)、M4(段 2)、M6(段 3。K5 の最後の凍結)、M7(段 4。T10 の最後の凍結)の実装と照らして確定した。置き換わった 2 文は段 2 と段 3 では今のまま効く。受け入れのセッションは 1 回の軽い受け入れと普段使いに替わった(J-5120–J-5122))。前は草案(2026-10-08、M3-0 の波 0)。M3 の Z7b の追記(2026-10-10。版の範囲の handshake。凍った記述子の検査は M4 の段 2 の前)あり。M4 の波 1 の V の追記(2026-10-10。段 2 の型と純粋な関数、C# のホストの部分 1)あり。M4 の段 2 の凍結の候補の追記(2026-10-14、V8。段 2 の案を移した S1–S13、互換の行列、凍った記述子)あり
  - m3-plan.md(第 1 版)の 3 の 20–28、3 の 33、3 の 49、3 の 50、13.4 と、14 章の A2、A6、A17、F13 に基づき、ブランチ `m2` の 9e9a2dc のコードと照らして書いた。フィールド番号の案は同じ波の [`.proto` の案](../design/policy-v2-proto-sketch.md)。
  - 2026-10-09 に、`.proto` の案と一緒にブランチ `m3` で `docs/` に入れた(M3-0 の波 1)。そのとき、M2 を入れた main の b357d02 と照らし直し、M2 の Codex の直しの波で動いた行番号(`KC/app/policy/failover.rs`、`KC/app/services.rs`、`CS/Koke.Policy.Sdk/IPolicy.cs`、`scripts/check.sh`)を直した。`PROTO` は 9e9a2dc から変わっていない。決定 1–19 は変えていない。あわせて、m3-plan 5 章の「M2 の Codex の見直しから」が Z7 に回した問い(答えと一緒に決めた命令。B9-01 と B6-03 の残り)が抜けていたので、決定 20(案)を足した。
  - CP-M3-0 の Codex の見直し(2026-10-10、束 C6。記録 `docs/design/m3-codex-review.md`)で、決定 20(案)の待つ activation の `along` の穴(待つ間の順、窓が消えたとき、解除のときの一部の失敗)と M4 の試験を書き足した(C6-02)。決定は変えない。
  - 確定は段ごとにする。パッケージと段の規則、handshake と版の範囲(決定 1–4)と SDK の公開 API(決定 16)は M3 の完了(Z7b と H1 の後)で、段 2(決定 5–11、15、17、20)は M4 の完了で、段 3(決定 12–14 と、決定 17 の段 3 の分)は M6 の完了で、それぞれ実装と照らして確定する。README の「そのマイルストーンで実際に確定する境界だけを書く」から外れるが、m3-plan 3 の 20 の「契約 v2 は M3-0 で 1 回設計し、実装は使うマイルストーンでする」による。(2026-11-20 に M7 のマージで、段 4 と一緒にまとめて確定した。J-8260)
  - 2026-10-09 の M3-0 の波 1b で、H1(決定 16 と、決定 15、20 の H1 の分)を入れ、末尾の追記 M3 の H1 に照らした結果と外れたところを書いた。
  - 2026-10-10 の M3 の波 3 で、Z7b(決定 3、4 の handshake と版の範囲)を入れ、末尾の追記 M3 の Z7b に書いた。
  - ADR-018 の決定 4 の「違う版」、決定 5(段 2 以降の接続)、決定 7 の handshake、決定 11 の代わりのバインドの範囲と宣言の残り方、決定 13 と、「後の拡張」の契約 v2 の項と、M2 の Codex の見直しの追記の 3(答えと一緒に決めた命令)を置き換え、決定 3 の手での退避の「決定を捨てる」を宣言について改め(案)、決定 2 と 8 を広げる(決定 19)。

パスの略: `KC/` = `crates/kokewm-core/src/`、`KP/` = `crates/koke-policy/src/`、`CS/` = `policy/`(C#)、`PROTO` = `proto/kokewm/policy/v1/policy.proto`。「段」は契約の版の番号(決定 2)。

## 背景

- ADR-018(M2)の契約は 1 つの版で、両側が完全一致を見る。kokeWM は `Hello.protocol_version` が `PROTOCOL_VERSION`(1)と同じときだけ受け(`KP/session.rs:12, 147`)、C# のホストも `Welcome.protocol_version` の完全一致を見る(`CS/Koke.Policy.Host/PolicySession.cs:20, 38-40`)。`Hello` と `Welcome` は field 1 に `protocol_version` を持つ(`PROTO:385-394`)。
- 変換は厳しい(ADR-018 決定 1)。知らない oneof の枝は `Missing`、知らない列挙の値は `BadEnum` になり(`KP/wire/convert.rs:22-24, 257-263, 1010-1046, 1102-1123`)、kokeWM はその FromPolicy を丸ごと WARN で捨てる(`KC/app/policy/remote/channel.rs:111-117`)。新しい命令を 1 つ混ぜた `Commands` は全部が消え、枝のない `Reply` の `Answer` は期限を外して、3 回続けば切られる。C# のホストは知らない種類の ToPolicy を読み飛ばす(`PolicySession.cs:67-69`)。
- 世界: kokeWM は要求と事象の前に、最後に送った世界と(serial を除いて)違えば World を丸ごと送る(`KC/app/policy/remote.rs:263-280`)。比べる中にポインタがある(`same_world`、`:349-365`。`PROTO:123` の `Point pointer = 7`)ので、ポインタが動いた後の事象と要求はほぼどれも World を丸ごと運ぶ(調査 A risks 8)。ポインタを読むのは新しい窓の置き場(`KP/floating.rs:215-229`、`CS/Koke.Policy.Sdk/WorldQueries.cs:21-35`、`CS/Koke.Policy.Sdk/NewWindow.cs:26`)と C# の workspace の切り替え(`CS/Koke.Policy.Sdk/Workspaces.cs:50-56`)。
- UI の木の場所として `Event` と `Command` の 100–199 を予約してある(`PROTO:225, 382`)。アニメーションと効果の宣言(設計書 §6.11 の `EffectRequest`)はまだない。
- workspace は契約にない。C# が `SetVisible` で隠し、所属を窓の札(`tag`)に書いて、起動し直したら札から取り戻す(`CS/Koke.Policy.Sdk/Workspaces.cs:6-24, 92`)。kokeWM は群を知らないので、vswitch、cube、expo(M4)を描けず、ext-workspace(M6)を出せない。
- バインドの寿命: `SetBindings` が組を置き換える(`KC/app/policy.rs:287-299`)。ホストが決めない間(去った、`Hello` の前、切った後、手での退避)は、ホストの callback のバインドが同じ鍵の FloatingPolicy のバインドとして働く(stand-in。`KC/app/policy/bindings.rs:98`、`KC/app/policy.rs:321-365`)。手での退避の間、ホストの送るものは答えも命令も捨てる(`KC/app/policy/failover.rs:23-24, 192`)。Supervisor の GiveUp は WARN を出すだけで(`KC/app/services.rs:557-560`)、ホストの宣言はそのまま残る。
- C# の SDK の公開の型は Wire.V1 の生成の型でできている(`CS/Koke.Policy.Sdk/IPolicy.cs:2, 20, 26`。SDK の 15 のファイルすべてと `CS/Koke.Policy.Default/DefaultPolicy.cs` が `Koke.Policy.Wire.V1` を使う)。
- M2 のスナップ(上の縁で最大化、最大化の窓を動かすと戻す)は Rust にある(`KC/wm/snap.rs`、`KC/app/interactive/snap.rs`。1b4fe94)。設計書 §0 の「タイリングやスナップは後でポリシーとして足す」からの逸脱として記録した(m2-plan 15.11、15.12、ADR-018 の「結果」)。
- これから足すもの(m3-plan): C# のソースのホットリロード(M3。1 つの接続の中で「世代」を替える。3 の 29)、M4 の効果(WF の一覧。13.1)、M6 の UI の木、タスクバーの toplevel の要求、ユーザーの決定 8 のデコレーションカーソル(13.4)。
- 現実の版ずれは「走っている古い kokeWM の下で、パッケージの更新の後に起動し直された新しいホスト」(Supervisor の起動し直し、M3 の H4 で入る終了コード 75、`kokectl policy restart` が `/usr/lib/kokewm/policy` の新しい DLL を起こす。3 の 20、3 の 34)。パッケージを出すのは M4 の後(m3-plan 11 章)。
- 本体は 1 MiB まで。越えた枠は `Decoder` が `TooLarge` で断り、接続が切れる(`PROTO:12-14`、`KP/wire/frame.rs:14`、`KC/app/policy/remote/channel.rs:115`)。

## 決定

1. **パッケージは `kokewm.policy.v1` の 1 つのまま、足し算で育てる**(m3-plan 3 の 20、A2、F13)。
   - 新しいメッセージ、フィールド、oneof の枝、列挙の値を同じ `PROTO` に足す。`proto/kokewm/policy/v2/` は作らず、C# の名前空間は `Koke.Policy.Wire.V1` のまま。「v2」は契約の世代の呼び名で、パッケージの名前ではない。
   - 番号は使い回さない。消すかわりに deprecated にする(決定 5)。`Event` と `Command` の 100–199 は UI の木にだけ使う(決定 12)。ほかの足し算は 100 より下の空いた番号に置く。
   - `.proto` が唯一のスキーマで、Rust の DTO が同じ形をし、変換が `..` と `_` なしで分解し、片側だけの足し算がビルドで落ちる、は ADR-018 決定 1 のまま。
   - 互換の検査(案。Z7b): 出した段ごとに `protoc --descriptor_set_out` の記録を `proto/kokewm/policy/v1/frozen/` にコミットし、試験が今のスキーマと比べる。出した段のメッセージ、フィールドの番号と名前と型、oneof の枝、列挙の値が消えたり変わったりしたら落ちる(名前を変えても wire は壊れないが、生成の型と利用者のソースが壊れる)。`reserved` は、範囲が縮むのをその番号に新しいフィールドが入るときだけ許す(段 3 で UI の木が 100–101 を使う。決定 12)。

2. **版の番号は機能の段にする**(3 の 20)。

   | 段 | マイルストーン | 中身 |
   |---|---|---|
   | 1 | M2(今) | M2 の `PROTO` の全部(main の b357d02。9e9a2dc から変わっていない) |
   | 2 | M4 | WorldDelta とポインタの移動、アニメーションと閉じる規則、workspace の群、スナップの区域、`ResetDeclarations`、宣言の断り、答えと一緒に決めた命令(決定 6–11、15、17、20) |
   | 3 | M6 | UI の木、`Request::Toplevel`、デコレーションカーソルと `DeclareImage`(決定 12–14) |

   - 1 つの「2」にしない。M4 の kokeWM と M6 の kokeWM を見分けられず、M6 の命令を 1 つ混ぜた束が M4 の kokeWM で丸ごと消える(背景)。
   - 段の中身は、その段を出すマイルストーンが main に入ったときに凍る。その後の足し算は次の段(M7+ は 4 から)にする。例外は handshake の `Hello.min_version` だけで、どの段にも属さず M3 の Z7b で入れる(段 1 が M2 のマージで凍った後。知らない kokeWM は読み飛ばす。決定 3)。 注(2026-12-06、judgment-log 148.2 の J-12291): 段 5(M8 は 2026-12-02 に `main` に入った)の凍結の候補に、ユーザーの答え「KM1+KM2+KM5 (Recommended)」(148.1 の J-12268)で `ActivationToken.from_press = 2` を足した。この文の「その後の足し算は次の段」はこのフィールドについて覆った(追記「M8 の段 5(凍結の候補)」の T0 の 2026-12-06 の注)。
   - **送り手は、選んだ段にあるものだけを送る。** 新しいメッセージ、oneof の枝、列挙の値、それに「送らないこと」の意味の変化(`World.pointer` を送らない、丸ごとの World を送り直さない)は、どれも 1 つの段に属する。列挙の値を 1 つ足すのも段を上げる変更である(kokeWM は知らない値で FromPolicy を丸ごと捨てる)。
   - kokeWM は、自分が解けても選んだ段の外にある命令と宣言を `check` で断る(種類ごとに 1 回 WARN。切らない)。ホストへは選んだ段の外のものを送らない(段 1 の SDK は知らない種類の要求に空の命令で答える(`CS/Koke.Policy.Sdk/PolicyBuilder.cs:275-277`)ので、`Request::Toplevel` を送っても可否の答えにならない)。

3. **handshake の形を凍結する**(3 の 20、F13)。次のものは、どの段でも変えない。
   - ホストが先に `Hello` を送り、kokeWM が `Welcome` と丸ごとの `World` を返す。区切り(varint の長さ + 本体)と本体の上限 1 MiB。`FromPolicy.hello = 1`、`ToPolicy.welcome = 1`、`ToPolicy.full_state = 4`。
   - `Hello { protocol_version = 1, host_name = 2, min_version = 3 }`。field 1 はホストが話せる最大の段、field 3 は最小の段。3 がない(0)ときは 1 と同じ。
   - `Welcome { protocol_version = 1 }`。kokeWM が選んだ段。
   - field 1 の番号と意味を残す(「話せる最大」は v1 のホストにとって「話す版」と同じ)ので、v1 のホストの `Hello { 1, name }`(`CS/Koke.Policy.Host/PolicySession.cs:33`)はそのまま通る。`min_version` を知らない kokeWM は field 3 を読み飛ばす(protobuf の未知のフィールド)。
   - handshake でほかのことを伝えたくなったら、`Hello` と `Welcome` に新しいフィールドを足す(段に属する)。選び方(決定 4)と上の番号は変えない。注(2026-10-24、M6 の波 2a の作業者 K2): この足し方で、段 3 に `Welcome.ui_limits = 2`(`UiLimits { max_nodes }`。UI の木のノードの上限。ユーザーの答え J-3648、m6-stage3-freeze 1.1)を足した。段 3 の接続にだけ送り、後の kokeWM は値を上げてよく下げない。

4. **版の範囲は両側で持ち、kokeWM が選ぶ**(3 の 20)。
   - kokeWM は `[MIN, MAX]` を持つ。`chosen = min(MAX, Hello.protocol_version)` が `max(MIN, Hello.min_version)`(`min_version` が 0 なら `protocol_version`)以上なら、`chosen` で `Welcome` を返す(重なりの最大)。重ならなければ、今の「違う版」と同じく切る(`SessionError::Version` に両方の範囲を載せ、WARN に出す)。`protocol_version` が 0 の `Hello` と、`min_version` が `protocol_version` より大きい `Hello` も断る。
   - ホストは `Welcome.protocol_version` が自分の範囲にあるかを見る(`PolicySession.cs:38-40` の完全一致を改める)。外なら今と同じく終了コード 1。
   - 範囲(案):

     | 時点 | kokeWM | 内蔵のホスト(SDK) |
     |---|---|---|
     | M3(Z7b) | [1, 1] | [1, 1] |
     | M4 | [1, 2] | [1, 2] |
     | M6 | [k, 3] | [2, 3] |

     - kokeWM は段 1 のホストを M4 の終わりまで必ず受ける(3 の 20)。M6 の下限 k を 2 に上げるかは M5a の計画で決め、この ADR に追記する。注(2026-10-29、M6 の波 4a の K5): k = 2(J-273 の (a))。M6 の kokeWM は [2, 3]。追記「M6 の k = 2」。
     - ホストも 1 つ前の段を受ける。版ずれの向き(背景の最後から 2 つ目)のとおり、古い kokeWM の下で新しいホストが起動し直されるため。
   - 限界: Z7b より前の kokeWM(M2 の完全一致)は、最大が 1 のホストとしか話せない。凍結した形でも直せないが、パッケージは M4 の後なので、配る形ではこの組は起きない。
   - 実装は Z7b(M3 の波 3。遅くとも M4 の始め): `Arbiter::hello` の選び方(`KP/session.rs:138-160`)、選んだ段を `Remote` と `bridge` が読める形、C# の `PolicySession` の検査。試験は proptest(どの範囲の組でも、選んだ段が両方の範囲にあるか、断るか)、v1 のホストの e2e、C# の xunit。

5. **壊す変更は段で切り替え、スキーマからは消さない**(3 の 20、A2)。
   - 段 2 から `World.pointer` を送らない(決定 7)。フィールドは `[deprecated = true]` を付けて残す。生成の型に残るので、`World.Pointer` を読む利用者のソースは壊れない。
   - 段 2 から丸ごとの World の再送をやめる(決定 6)。`ToPolicy.full_state` は残し、`Welcome` の後と `Resync` の答えにだけ使う。
   - `reserved` にして消すことはしない。生成の型からフィールドが消え、利用者のソースが壊れる(14 章 A2 の「採らなかったもの」)。
   - deprecated は生成の型に印を付ける。prost 0.14.4 は `#[deprecated]` を付け(`prost-build-0.14.4/src/code_generator.rs:436-438`)、C# の生成は `Obsolete` を付ける(M4 で印を付けるときに生成し直して確かめる。prost-derive 0.14.4 が `#[allow(deprecated)]` を足すのは deprecated の列挙の値と oneof の枝だけ(`prost-derive-0.14.4/src/lib.rs:293-295, 413-415`)なので、deprecated のフィールドの `Message` の実装が警告を出さないかもそのときに確かめる)。Rust は `-D warnings`(`scripts/check.sh:24, 27`)、C# は `TreatWarningsAsErrors`(`CS/Directory.Build.props:7`)なので、段 1 を話す変換(`KP/wire/convert.rs` の World)と SDK の写しの所だけで deprecated を許す。
   - 段 1 の命令(`SetVisible`、`SetTag`)は deprecated にしない。段 2 以降も使える(群とは別の「ポリシーが隠す」と、窓の札)。

6. **World は差分にする(段 2、M4)**(3 の 21)。
   - 丸ごとの `World` は、`Welcome` の後と、ホストの `Resync`(FromPolicy の新しい枝)への答えにだけ送る。ほかは、要求と事象の前に、最後に送った世界と違えば `WorldDelta` を送る(比べ方は `Remote::send_with` のまま)。
   - `WorldDelta { serial, base, windows, removed, outputs, stack, window_focus, keyboard_owner, groups }`。`base` はそれを当てる世界の serial。`windows` は足した窓と変わった窓の `WindowInfo` を丸ごと、`removed` は去った窓の ID。出力、重なり、フォーカス、キーボードの持ち主、群は、変わったときだけ包みのメッセージで丸ごと送り、包みがなければ変わらない(proto3 の repeated は「空」と「変わらない」を分けられないため)。
   - 差分の計算と当て方は koke-policy の純粋な関数にする。proptest で `apply(prev, delta(prev, now)) == now` と、同じ世界の差分が空なことを見る。ホストの側は SDK が当てる(決定 16)。
   - ホストは `base` が手元の世界の serial と違えば `Resync` を送って丸ごとの World を待つ(その間の要求には手元の世界で答える)。正しい実装では起きない安全弁である。
   - 事象は今のまま送る(理由、対話の始め、修飾子の離れなど、世界の差にない意味を運ぶ)。FloatingPolicy はプロセスの中で、今のまま丸ごとの `contract::World` を受ける。
   - 段 1 の接続では、ADR-018 決定 5 のとおり丸ごとの World を送る。
   - 理由: ポインタの動きのたびに World が丸ごと流れ(背景)、M4 で群と窓が増えると費用が窓の数に比例する。ADR-018 の代替案の「日常の窓の数では差分の利が小さい」は、ポインタの分を数えていなかった。

7. **ポインタを World から出す(段 2、M4)**(3 の 21)。
   - ポインタの位置は、要る要求と事象にだけ付ける: `Manage.pointer`(新しい窓をポインタの下の出力に置く)、`Binding.pointer`(C# の workspace の切り替えはポインタの下の出力)、`InteractiveStarted.pointer`。`Activate` には付けない(窓が決まっている)。要るものが見つかれば、段を上げて足す。 注(2026-12-05、段 5 の 4 度目の改め): ホバーの知らせ `PointerHover.pointer` は段を上げずに段 5 の凍結の候補に足した(ユーザーの答え: judgment-log 147.1 の J-12198。追記「M8 の段 5(凍結の候補)」の T0 の注)。位置を要るものにだけ付ける形は同じ。
   - 段 2 以降の接続では `World.pointer` を送らない。Rust の `contract::World` の pointer は Option になり、段 1 の接続でだけ埋める(`KP/wire/convert.rs:546` の `required` を改める)。FloatingPolicy も要求の pointer を読む(同じ契約)。
   - SDK は、ポインタの付いた最後の要求か事象の位置を自分の World に写して `IPolicy` に渡す(`OutputUnderPointer` の形を保つ)。付いていない事象の間は、その位置のまま。

8. **アニメーションと効果は宣言にし、Rust が毎フレーム実行する(段 2、M4)**(3 の 22、設計書 §6.2、§6.11)。
   - `AnimationSpec { effect, duration_ms, curve }`。
     - effect は組み込みの列挙(案: NONE、FADE、ZOOM、ZAP、SQUEEZIMIZE、SLIDE、CROSSFADE)。M4 の計画で 13.1 の WF の一覧に合わせて決め、段 2 を出すときに凍る。
     - duration_ms は上限でクランプする(案 5 秒。13.1 の WF の値でいちばん長いのは startup の 600 ms)。
     - curve は `Spring { stiffness, damping, mass } | CubicBezier { x1, y1, x2, y2 } | Lut(2–64 点)`。なければ linear。WF の circle と sigmoid は Lut か Bezier で書く。
     - 効果ごとのパラメータ(zoom の始めの倍率など)は、要れば段 2 の中で任意のフィールドとして足す(M4 の計画)。
   - 開くは `ManageReply.open`。なければ動かさない(FloatingPolicy の答えも動かさない)。
   - 最小化、workspace の切り替え、配置(大きさの状態を含む)は、命令の任意の `transition`(`SetMinimized`、`ActivateGroup`、`Place`、`SetState`)。なければすぐ。
   - 契約に時刻の点は載せない(長さと曲線だけ。今の契約の時間も相対の `budget_ms` だけ)。始めの時刻は Rust が付け、ADR-006(M3-0 で書く)の目標の提示時刻で引く。指定が変わったら、値と速度を保って retarget する(設計書 §6.2)。
   - 利用者の GLSL は契約に入れない(2026-10-08 のユーザーの決定 4。M4 の後)。効果は組み込みのシェーダとパラメータだけ。
     - 注(2026-10-22、M6 の波 0): この項の 2 文を段 4 から改める案を ADR-032(C# で定義する効果とシェーダ。草案、ユーザーの確かめ待ち。決定 2)に書いた: 段 4 からホストが効果をデータで定義でき、GLSL の源を `DeclareShader` で送り、kokeWM がコンパイルして検査する(M7)。ADR-032 が承認されるまでこの項は今のまま効き、段 2 と段 3 は組み込みの効果とパラメータだけ。承認されたら、この ADR のステータスを「一部置き換え済み(決定 8 のこの 2 文 → ADR-032)」にする。
     - 注(2026-10-23、ユーザーとの相談): ユーザーが答え、ADR-032 を書き直した(仮を外した。judgment-log 62 章)。段 4 から送るのは GLSL の源でなく SPIR-V(源の言語は問わない。kokeWM は glslc を回さず、子プロセスで検査する。ADR-032 決定 2、5–7)。効果、物理(`WindowSimulation`)、概観のモード(`OverviewMode`)もデータで定義でき、組み込みも C# の既定のパッケージになる(ADR-032 決定 4、13–15)。この項は段 2 と段 3 で今のまま効き、段 4 の凍結(M7)でこの ADR のステータスを「一部置き換え済み(決定 8 のこの 2 文 → ADR-032)」にする。
     - 注(2026-11-20、M7 のマージ。ユーザーの答え Q2 の (a)。judgment-log 121.10 の J-8260): この ADR のステータスを「一部置き換え済み(決定 8 の 2 文 → ADR-032 決定 2)」にした。段 2 と段 3 ではこの 2 文が今のまま効く。

9. **閉じるアニメーションは、前もって宣言した規則の表だけで Rust が決める(段 2、M4)**(3 の 22)。
   - surface が消えてからホストに聞いて待てない(閉じる窓は ghost のスナップショットで、その場で始める。設計書 §6.2)。
   - `SetAnimationRules { rules }` は組を置き換える(`SetBindings` と同じ)。`AnimationRule { trigger, match, spec }`、`WindowMatch { app_id(空は全部), roles(空は全部) }`。役割は NORMAL と DIALOG(`WindowInfo.parent` のある窓)。前から見て最初に合った規則を使い、合わなければ動かさない。
   - trigger は段 2 では CLOSE だけ。クライアントが自分で始める変化(クライアントの求めの最小化など)に要れば、段 2 を出す前に足す(M4 の計画)。
   - 規則は宣言の組に入る(決定 15)。ホストが去っている間も最後の表が効く。

10. **workspace の群は合成器に見え、持ち主はポリシーにする(段 2、M4)**(3 の 24)。
    - 命令: `DeclareGroups { groups }`(組を置き換える。`GroupDecl { id, name, output(HeadIdentity。なければどの出力でも), cell(格子の列と行。なければ格子の外) }`)、`SetGroup { id, group(なければ群なし) }`、`ActivateGroup { output, group, transition }`。新しい窓は `ManageReply.group`(なければ置いた出力の今の群)。
    - 世界: `WindowInfo.group`、`OutputInfo.active_group`、`World.groups`(宣言された群)。起動し直したホストと新しい世代は、札に頼らず世界から群を取り戻す(3 の 49)。
    - kokeWM は所属と出力ごとの今の群を持ち、見せるかを純粋な規則で決める: 最小化でなく、`hidden_by_policy` でなく、群がないか窓の出力の今の群と同じ。vswitch、cube、expo を描き、M6 で ext-workspace に出すのはこの状態から。
    - 決めるのはポリシーで、kokeWM は命令なしに群を変えない。例外は kokeWM が自分で窓の出力を変えるとき(対話の移動の落とし、出力が抜けたときの rehome)で、M4 の計画の L0 の表で決める(案: 移動の落としは移った先の出力の今の群へ移してポリシーに知らせる(WF と同じ)、rehome は群を変えない)。
    - `GroupId` はポリシーが振る(`CallbackId` と同じ)。宣言から消えた群の窓は、その窓の出力の今の群へ移す。
    - FloatingPolicy に落ちている間(去った、GiveUp、手での退避)は群をそのままにし、群の切り替えだけを Rust の組み込みの動作として受ける(M6 の ext-workspace の activate など)。窓は動かず、隠れた窓は隠れたまま(ADR-018 決定 3 の「並べ替えない」)。
    - 段 1 の `SetVisible` と札の方式は、段 1 のホストのために残す。段 1 のホストが接続したら、kokeWM は群で隠れていた窓を `hidden_by_policy` に移してから群を消す(画面は変わらず、段 1 のホストが見える形になる。案)。

11. **スナップは区域の宣言にし、毎フレームの判定と予告は Rust が続ける(段 2、M4)**(3 の 26、3 の 33)。
    - この決定で M2 のスナップの逸脱(背景)を正す。区域をポリシーの宣言にし、移動の一歩ごとにはポリシーに聞かない(設計書 §6.11)。
    - `DeclareSnapZones { zones }`(組を置き換える)。`SnapZone { id, outputs, trigger, result }`。
      - outputs は `HeadIdentity` の組(空は全部の出力。空でないフィールドが合えば合う)。
      - trigger は `{ edge(上、下、左、右と四隅), depth, corner }`。depth は使える領域の縁から内へ測る論理 px で、縁の外(パネルの上)も入る。corner は四隅の、縁に沿った長さ。
      - result は `Maximize | Rect`。Rect は使える領域の割合(0–1)。
    - 既定の区域は M2 の規則と同じ: どの出力も上の縁、depth 10(`KC/wm/snap.rs:12` の `THRESHOLD`)、結果は最大化。ホストのない設定と kokeWM の起動の後、段 1 の接続、GiveUp、手での退避、`ResetDeclarations` の後はこれ(ホストが去っている間は最後の宣言を保つ。決定 15)。空の宣言はスナップなし。
    - Rust が続けて持つもの: 押した所から 10 px の閾値、その縁の先に別の出力があればスナップしない規則(`top_edge`、`KC/wm/snap.rs:28-45`)、予告の描画(`SceneLayer::SnapPreview`。色は組み込み、`KC/app/interactive/snap.rs:43`)、最大化の窓を動かすと戻す規則、VT の切り替えとロックで終わった移動はスナップしない規則、戻る場所の記憶。Rect の結果から戻すのも最大化と同じにする。
    - ポリシーには今のとおり始めと終わりの 1 回ずつ知らせる(`InteractiveStarted`、`WindowChanged { reason: Interactive }`)。終わりに、落とした区域の ID を `WindowChanged.snap_zone` で付ける(案)。

12. **UI の木は差分で宣言し、役割のノードは Rust が実行する(段 3、M6)**(3 の 23、設計書 §6.11)。
    - 予約の 100–199 のうち、`Command` の 100(`ui_declare`。1 つの場所の木を丸ごと)と 101(`ui_patch`。差分)、`Event` の 100(`ui`。Custom のノードの事象)を使う。残り(`Command` の 102–199、`Event` の 101–199)は UI の木のために予約に残す。
    - 場所(slot)は、窓の合う規則ごとのデコレーションと、出力の上の UI(M6 の InteractiveScreenshot などの UI)。ノードの形、スタイル(CSS のサブセット)、差分の操作は M6 の計画で決め、段 3 を出すときに凍る。
    - ノードの役割は Close、Maximize、Minimize、Move、ResizeEdge(辺)、Title、Custom(id)。役割のノードは C# なしで Rust が実行する(押したら閉じる、ドラッグで動かす、題を出す)。C# に返すのは Custom の事象だけ。
    - `ResetDeclarations`(決定 15)の後に、木を丸ごと宣言し直せる。ホストが戻るまで最後の木を保ち、GiveUp と手での退避で組み込みの木(同じ UI の木として Rust が持つ。設計書 §6.11)に戻す。
    - insets(枠の大きさ)が変わる宣言と差分は、1 つのトランザクション(`wm::txn`)で全部の窓を configure し直す。
      - 注(2026-10-22、M6 の波 0): m6-plan 3 の 30(J-412)と ADR-031(草案)決定 9 で、insets が変わる窓だけを configure し、木と insets と当たりと配置を窓ごとの 1 つの保留の revision で確定する形に狭めた。段 3 の追記(K5)でこの項を改める。
    - ノードの ID は SDK が振り、`CallbackId` と同じく上位 16 ビットに世代を入れる(案。3 の 29 の `CallbackId` の形を広げる)。kokeWM は中身を読まない。
    - 注(2026-10-23、ユーザーとの相談。ADR-031 の「ユーザーとの相談(2026-10-23)」と決定 30–46、judgment-log 61 章): この項のいくつかの文は段 3 の追記(K5)で改める。(a) 場所はデコレーションだけで、出力の上のポリシーの UI(overlay)は段 3 に入れない(kokeWM の自分の覆いは契約の外)。(b) C# に返すのは Custom の事象に加えて、先に評価できない状態の変化の知らせ `Event.ui_state`(ホストが組み直して窓ごとの差分を送る。毎フレームではない)。(c) insets は窓の状態の場合分けを持ち、窓の状態の configure に乗る。(d) GiveUp と手での退避で戻る「組み込みの木」は、C# の既定のパッケージの最後に良かった宣言(kokeWM が状態のディレクトリに写す)で、写しがないときだけ Rust の非常の枠。(e) ノードの ID は世代に依らない構造の ID で、ホットリロードは差分で当てる。(f) スタイル(「CSS のサブセット」)に状態の場合分け、暗黙のアニメーション(ばね)、対話の値の結び、リッチな塗り(背景のぼかし、グラデーション、画像、光、ブレンド)が入る。決定 8 の「アニメーションは宣言、Rust が毎フレーム実行」はそのまま守る。

13. **toplevel の外からの要求は決定点にする(段 3、M6)**(3 の 25、A17)。
    - タスクバー(wlr-foreign-toplevel-management)からの activate、close、最小化、最大化、fullscreen、`set_rectangle` を `Request::Toplevel { id: PolicyWindowId, action }` にし(3 の 25 の `window` は、`Manage` と `Activate` に合わせて `id` と呼ぶ)、activation と同じ決定点を通す: 期限 100 ms。期限が過ぎるかホストがいなければ FloatingPolicy の答え(`allow`)。答えは `Activate` と同じ形(`allow` と、その前に送る命令)。
    - ID は契約の `PolicyWindowId`。`wm::export` の `ExportId` から `WindowId` への写像は app に置く(内部の型を契約に出さない。ADR-007 の追記 M2 の 1)。
    - ADR-018 決定 2 の決定点は 4 つになる。

14. **デコレーションカーソルは宣言にし、画像は内容のハッシュで 1 回だけ送る(段 3、M6)**(3 の 27、13.4、A17)。
    - `DeclareCursor { id, look, hotspot, scope, form, brightness }`。
      - look は画像(`DeclareImage` の sha256)か UI の小さな木。
      - scope は全体、窓の規則、UI のノードの hover。重なったら hover > 窓 > 全体。
      - form は置き換えか、普通のカーソルの飾り。
      - brightness は 0 なら 1.0。HDR の明るさは宣言したときだけ(13.4)。
      - 同じ id の宣言は置き換え、look のない宣言はそのカーソルを消す。
    - `DeclareImage { sha256, width, height, scale, rgba }` は FromPolicy の枝にし、1 枚を 1 つのメッセージにする。rgba は premultiplied の RGBA8 で、色は SDR(1.0 = reference white)。
      - 本体が 1 MiB を越えると kokeWM の `Decoder` が接続を切るので、SDK は宣言のときに符号化した大きさを見て断る(読み込みの失敗にする)。3 の 27 の「kokeWM の側の 1 MiB の検査」は、この上限(越えた枠は断れず接続を切る。`KC/app/policy/remote/channel.rs:115`)と下の大きさの上限で行う。
      - kokeWM は、`rgba` の長さ = width × height × 4、大きさの上限(案: 256 × 256)、scale の範囲、sha256 の一致を確かめ、合わなければ断る。sha256 の検算は app で行う(`sha2` は M3 で kokewm-core に入る。m3-plan 3 の 44)。koke-policy の依存は増やさない(ADR-007 の追記 M2)。
      - kokeWM は画像をハッシュで持ち、世代とホストの再起動をまたいで使い回す。画像の置き場は宣言の組に入れない(Reset と GiveUp で消さない)。どのカーソルも使わない画像は、予算(案 16 MiB)を越えたら古いものから捨てる。台帳に `policy.images`(件数とバイト数。ADR-005)。
      - SDK は接続ごとに、各画像を最初に使う前に 1 回送り、世代の差し替えでは送り直さない。kokeWM は FromPolicy を受けた順に扱い、`DeclareImage` を後の `Commands` の検査より前に置き場に入れる。kokeWM の知らないハッシュを名指すカーソルの宣言は断る(未知の ID と同じ)。
      - 手での退避の間も `DeclareImage` は置き場に入れる(画像は組の外で、捨てると、取っておいた宣言(決定 15)を戻したときにカーソルが未知のハッシュを名指す)。
    - 描き方は 13.4 のとおり。C0 のカーソルのタイルで合成し、普通のカーソルは M5a からプレーンのまま。置き換えの間はその出力のプレーンを使わない。キャプチャのメタデータのモードには普通のカーソルの絵だけを送る。
      - 注(2026-10-29、M6 の波 4a の作業者 C2。m6-plan 4.8、12 の 27。judgment-log 81.3): 飾り(DECORATE)は普通のカーソルの下(背後と外側)に描き、プレーンでも合成でも同じ順。飾りか置き換えが見える出力では primary を合成する(m5a-tables 1.2 の行 7a、2.1 の行 3a)。重なった scope は hover > 窓 > 全体で、同じ順位では先に宣言したもの(同じ id の宣言はその場所で置き換え)。
      - 注(2026-11-26、M8 の普段使い。judgment-log 140 章): 「キャプチャのメタデータのモードには普通のカーソルの絵だけを送る」は、`config.toml` の `[capture] policy_cursor = "theme"`(既定)のときの規則になった。`"embed"` は出力のメタデータの共有にポリシーのカーソルを描いて透明な絵を送り、`"image"` はポリシーのカーソルの絵を送る(ADR-009 の追記「M8 の普段使いの画面共有のポリシーのカーソル」。ユーザーの決め J-10425、J-10426)。契約(段 5)、proto、SDK は変えない。
    - ホストが去っている間は最後の宣言を保ち、GiveUp と手での退避で普通のカーソルに戻る(決定 15)。
      - 注(2026-10-29、M6 の波 4b の作業者 C5。m6-plan 5 章の C5。judgment-log 82 章の C5 の節): SDK の面は `PolicyBuilder.Cursors(params Cursor[])`(1–64、1 回。id は渡した順に 1 から)で、開き(接続と世代の始め。決定 15 の Reset の後の束)で全部を宣言する。`Cursor` は画像か飾りのノードの小さな木(窓の状態、`Bindable`、窓の文字を読まない。組 1 つの構造の ID)、hotspot、scope、form、brightness(既定 1)で、kokeWM が断るかクランプする値と木は作るときに例外。画像は決定 16 のとおり接続ごとに 1 回(`UiSession`。世代の差し替えで送り直さない)、`UNKNOWN_IMAGE` の断りでその画像のカーソルと一緒に 1 回送り直す。wire への写しはホスト(`WireMapping.Cursor.cs`)。

15. **宣言の組の寿命を 1 つの規則にする(段 2、M4)**(3 の 49、A6)。
    - 組: バインド(`SetBindings`)、閉じる規則(`SetAnimationRules`)、スナップの区域(`DeclareSnapZones`)、群の定義(`DeclareGroups`)、カーソル(段 3)、UI の木(段 3)。
    - `ResetDeclarations`(段 2 の命令)は組を組み込みの既定に戻す。
      - バインドは FloatingPolicy の宣言(`FloatingPolicy::bindings()`。宛先は FloatingPolicy)、閉じる規則はなし、スナップの区域は上の縁の最大化(決定 11)、カーソルは普通のカーソル、UI の木は組み込みの木。
      - **群の組み込みの既定は「今の群のまま」**にする。Reset、GiveUp、手での退避は群を消さず、群を変えるのは `DeclareGroups` だけ(決定 10。窓が一度に出たり隠れたりしないため)。例外は段 1 の接続(決定 10 の最後の案)。
    - ホストは、接続の最初の `Commands` と世代の差し替えのたびに、`ResetDeclarations` とその後の宣言を **1 つの `Commands`** で送る(SDK が守る)。kokeWM は 1 つの `Commands` を 1 つの束として続けて当てる(`KC/app/policy.rs:507-522`、`KC/app/arrange.rs:61`)ので、その間に入力もフレームも挟まらない。宣言の差は束の後の状態で比べる(UI の insets が変わらなければ configure し直さない)。
    - 世代の番号は送らない(ホストの世代はプロセスごとに 1 から数え直すため)。kokeWM は接続と Reset の回数をログ(INFO の 1 行)にだけ数える。古い世代の要求の答えは、ホストが `CallbackId` の上位 16 ビットで見分ける(3 の 29。kokeWM は変えない)。
    - 段 1 の接続には Reset がない。今のとおり `SetBindings` が組(バインドだけ)を置き換え、ホストは世代を替えるたびに `SetBindings` を必ず送る(空でも。3 の 29)。
    - 段 2 以降の kokeWM が段 1 の接続を選んだら、Welcome の時にバインド以外の組(閉じる規則、区域、カーソル、UI の木)を組み込みの既定にする(案)。段 1 のホストはそれらを宣言も Reset もできず、前の段 2 以降のホストの宣言が接続の間ずっと残るため。バインドは前の組を保ち、段 1 のホストの `SetBindings` が置き換える(今のとおり)。
    - 場面ごとの表:

      | 場面 | 組 | ホストの callback のバインド |
      |---|---|---|
      | kokeWM の起動、ホストのない設定 | 組み込みの既定 | — |
      | ホストが `Hello` を言う | 前の組を保つ。段 2 のホストは最初の束で Reset と宣言。段 1 の接続はバインド以外を既定に(上の案) | ホストが決める |
      | 世代の差し替え(同じ接続) | 段 2: Reset と宣言の 1 つの束。段 1: `SetBindings` | ホストが決める |
      | ホストが去った(プロセスの終わり、切断、`Hello` の前、起動し直しの待ち、`kokectl policy restart`) | 最後の組を保つ | stand-in(同じ鍵の FloatingPolicy のバインド、なければ何もしない) |
      | GiveUp(20 秒に 5 回) | 組み込みの既定(群は保つ) | 組み込みの既定のバインドだけ |
      | 手での退避(Mod+Ctrl+Shift+P) | 組み込みの既定(群は保つ)。ホストの組は kokeWM が取っておき、戻すときに当て直す | 組み込みの既定のバインドだけ |
      | GiveUp の後の `kokectl policy restart` | 新しいホストの最初の束で替わる | ホストが決める |

    - **stand-in の置き場**(14 章の A6 で ADR-022 に回した問い): stand-in は「ホストが去っている間」だけにし、GiveUp と手での退避では組み込みの既定に戻す。ADR-018 決定 11 の振る舞い(手での退避の間も stand-in が働き、ホストの宣言はホストが止まっても残る)を変える。
      - 理由: 手での退避と GiveUp は、ホストの振る舞いを信じられないときの逃げ道で、既知の状態(組み込みの既定)に戻すのがよい。stand-in のままだと、FloatingPolicy が結ばないホストの鍵(C# の workspace の鍵)は飲まれて何もせず、クライアントにも届かない。壊れた宣言(閉じる規則、区域、カーソル、UI の木)も残る。
      - 去っている間(Supervisor の起動し直しは 0.5–4 秒)は、今のとおり最後の組と stand-in のほうが乱れが少ない。
    - kokeWM の変更(M4。段によらない kokeWM の振る舞いで、入れた後はどの段の接続にも当てる):
      - Supervisor の `GiveUp(ServiceId::PolicyHost)` を policy に知らせる(今は WARN だけ。`KC/app/services.rs:557-560`)。
      - 手での退避(`KC/app/policy.rs:369-374`)で組を既定に替え、戻すときにホストの組を当て直す(バインドの断りは今の `set_base` と同じく知らせ直す)。
      - 手での退避の間、ホストの送るものは今のとおり捨てる(`KC/app/policy/failover.rs:23-24, 192`)が、宣言(`ResetDeclarations` と組の命令)だけは当てずに取っておく組に入れ(案。ADR-018 決定 3 の「その決定を捨てる」を宣言について改める)、`DeclareImage` は置き場に入れる(決定 14)。退避の間にホットリロードがあっても、戻したときにホストの今の組が当たる。
    - 画像(決定 14)は組に入れない。

16. **SDK の公開 API は版をまたいで保ち、Wire の型を出さない(M3 の H1)**(3 の 50、A2、F13)。
    - K2 の雛形が `~/.config/kokewm/policy/` に写された後は、利用者のソースが SDK の公開 API に依る。H1 で SDK を自前の型(World、WindowInfo、OutputInfo、`Changes` の命令など)に替え、Wire を写しの内側に閉じる。公開の型のシグネチャに Wire と Google.Protobuf の型がないことを、xunit が反射で確かめる。
    - SDK が段の差を吸収する: WorldDelta を当てて丸ごとの World を `IPolicy` に渡す(決定 6)、要求のポインタを World に写す(決定 7)、宣言の組を Reset から 1 つの束で送る(決定 15)、画像を 1 回だけ送る(決定 14)。
    - 選んだ段は SDK の文脈(`[PolicyEntry]` の `Create` が受ける `PolicyContext`。m3-plan 4.5)から読める。選んだ段にない機能の宣言は送らず、種類ごとに 1 回 WARN を出す(ホストの状態のファイルにも)。kokeWM が束を丸ごと捨てることを防ぐため。
    - SDK の版の印 `[assembly: KokeSdkApi(N)]`(3 の 39)は SDK の公開 API の版で、契約の段とは別に数える。公開 API は消さずに `Obsolete` で残す。
    - H1 の切り離しを削る順(m3-plan 2.4)で削ったときは、雛形は Wire.V1 の型のまま出し、壊す変更は決定 5 の deprecated で避ける。

17. **v2 の検査は v1 と同じ原則にする**(3 の 28、ADR-018 決定 8)。
    - 未知の ID(窓、出力、群、区域、カーソル、UI のノード、画像のハッシュ)を名指すものは無視する。数はクランプし、NaN と無限は断る。数と長さの上限(案。`.proto` の案の表)を越える宣言は、その項目だけを断ってほかを残す(バインドと同じ)。
    - 選んだ段の外のものは断る(決定 2)。
    - 宣言で断ったものは、段 2 から事象 `DeclarationsRefused` で知らせる(案。今の `BindingsRefused` を宣言の全部に広げる。ホットリロードで利用者が自分の誤りをログと状態のファイルで見られる)。命令の断りは今のとおり DEBUG のログだけ。
    - 検査は今のとおり `koke_policy::check` が当てる直前の世界で行い、Rust の DTO だけを見る(`KP/check.rs`)。
    - 今の check は 1 つの束の命令をすべて束の前の世界 1 つで見る(`KC/app/policy.rs:507-511`、ADR-018 決定 8)。段 2 からは、同じ束の前の宣言に依る命令(`DeclareGroups` の後の `SetGroup`、`ActivateGroup`)を、その宣言を足した組で検査する。そうしないと、決定 15 の「Reset と宣言を 1 つの束」で、最初の接続のホストが群を宣言してすぐ切り替える束が、未知の群として断られる。

18. **実装の時期**

    | いつ | 中身 | 項目 |
    |---|---|---|
    | M3 の波 2 | SDK の公開 API の切り離し(決定 16) | H1 |
    | M3 の波 3(遅くとも M4 の始め) | handshake の範囲(決定 3、4)、互換の検査(決定 1 の案) | Z7b |
    | M4 の始め | 段 2(決定 5–11、15、17、20)と、kokeWM の宣言の組の寿命 | M4 の計画(13.1 の土台) |
    | M6 | 段 3(決定 12–14) | M6 の計画 |

    - 段 2 と段 3 の細部(列挙の値、上限、UI の木の形)は各マイルストーンの計画で詰め、この ADR の追記にする。フィールド番号は `.proto` の案に従う。

19. **ADR-018 との関係**

    | ADR-018 | この ADR | いつから |
    |---|---|---|
    | 決定 2(同期の決定点は 3 つ) | 4 つ目の決定点 `Request::Toplevel`(決定 13) | 段 3 |
    | 決定 3 の手での退避(何も送らず、その決定を捨てる) | 宣言だけは当てずに取っておき、戻すときに当てる。`DeclareImage` は置き場に入れる(決定 14、15。案) | M4 |
    | 決定 4 の「違う版」で切る | 範囲が重ならないときに切る(決定 4) | Z7b |
    | 決定 5(全状態を渡し差分は送らない、World にポインタ、workspace は契約に入れない) | WorldDelta、ポインタは要求に、群は契約に(決定 6、7、10)。段 1 の接続は決定 5 のまま | 段 2 |
    | 決定 7 の handshake(同じ版のときだけ受ける) | 凍結した形と範囲(決定 3、4) | Z7b |
    | 決定 8(検査の表) | 広げる(決定 17) | 段 2、3 |
    | 決定 11 の代わりのバインドの範囲(手での退避を含む)と、ホストの宣言が止まっても残ること | 宣言の組の寿命(決定 15) | M4 |
    | 決定 13(UI の木の予約) | 100、101(Command)と 100(Event)を使い、残りを予約(決定 12) | 段 3 |
    | 「後の拡張」の契約 v2 の項 | この ADR | — |
    | 代替案の「World の差分を送る」「handshake で版の範囲を交渉する」 | 採る(決定 4、6) | — |
    | 結果の「逸脱(スナップ)」 | 区域の宣言で正す(決定 11) | 段 2 |
    | Codex の見直しの追記の 3(答えと一緒に決めた命令はホスト自身の命令として当たる) | 答えと一緒に当てるか捨てる(決定 20。案)。段 1 の接続は追記の 3 のまま | 段 2 |
    | Codex の見直しの追記の 2(種類の違う答えは代わりの答え) | 保つ。答えと一緒に決めた命令も捨てる(決定 20) | 段 2 |

    - ほかの決定(1、3 の手での退避の宣言を除く全部、6、9、10、12)はそのまま。決定 6 の「ID は再利用しない」は kokeWM が振る ID(窓、出力)の規則で、ポリシーが振る ID(群、区域、カーソル、UI のノード)は `CallbackId` と同じく宣言したポリシーのもの。ADR-018 を確定するとき、ステータスに「決定 3 の一部、4 の版、5、7 の handshake、11 の一部、13 と、Codex の見直しの追記の 3 は ADR-022 が段ごとに置き換える」と書く(README には一部の置き換えのステータスの書き方がないので、そのときに決める)。

20. **答えと一緒に決めた命令は、段 2 から答えと一緒に当てるか捨てる(段 2、M4。案)**(m3-plan 5 章の「M2 の Codex の見直しから」の Z7。B9-01 と B6-03 の残り。ADR-018 の Codex の見直しの追記の 2 と 3)。
    - 今(段 1): C# のホストは、`Decide` と同じときに決めた命令(`IPolicy.TakeCommands`。`Workspaces` が activation を許すときの workspace の切り替え、`Raise`、`Focus` など)を、`Answer` の直前に別の `Commands` で送る(`CS/Koke.Policy.Host/PolicySession.cs:62-64`)。kokeWM はそれをホスト自身の命令として当てる。答えが期限を過ぎて捨てられても、種類の違う答えが代わりの答えに替わっても、kokeWM の打鍵の門が activation を止めても当たる(`KC/app/policy/failover.rs:6-11`)。害は、FloatingPolicy が断った activation でも workspace の切り替えとフォーカスが起きうること。
    - 段 2 から、ホストはそれを `Answer.along`(`Commands`。`.proto` の案の 4.6)に入れ、別の `Commands` にしない。kokeWM は答えを当てるときに、`along` を先に同じ束で当てる(今の「命令の後に答え」の順)。答えを捨てるときは `along` も捨てる。
      - 捨てるのは、期限を過ぎた答え、種類の違う答え、手での退避の間の答え、kokeWM の門で止まった activation(答えのときの打鍵。`KC/app/activation.rs:342-343`)。
      - 門の検査は答えのときに `along` より先に行う(門で止まった activation の `along` は当たらない)。
      - lock の解除か map を待つ activation では、`along` も一緒に待ち、当てるときの世界で検査する(案)。【CP-M3-0 の見直しの C6-02(2026-10-10)で穴を書き足した。M4 で確定する】
        - 待つ activation は命令を持つ(`Waiting::Allowed { along }` の形)。待つ間に対象の窓が消えたら `along` も捨て、`AnswerDropped` を出す(今の `go_on_with_activation` は窓がなければ黙って返り、`Waiting` は命令を持てない)。
        - 解除のときは今の世界で `along` を検査し、activation と 1 つの束で当てる。待つ間に届いた別の命令の後に当たることを契約にする。
        - 解除のときの検査で一部の命令だけが落ちたとき、その命令だけ捨てる(決定 8 の検査の表のとおり)か全部捨てるかは、M4 で決める。
    - 種類の違う答えは答えのないものとし、持っていた代わりの答えをその場で当てる規則(B9-02。`KC/app/policy/failover.rs:201-211`)は段 2 以降も保つ。そのとき `along` は捨てる。
    - 捨てた答えは事象 `AnswerDropped { seq }` でホストに知らせる(段 2。案)。手での退避の間は知らせない(ホストの送るものを全部捨てる間なので)。SDK は、捨てられた答えのために進めた自分の状態を、世界から作り直す。同梱の `Workspaces` は段 2 で群を世界から読む(決定 10)ので、知らせがなくても次の事象で揃う。知らせは利用者のポリシーの私的な状態のためにある。
    - M4 の群で activation の付随の命令をなくす案(群の切り替えを、許された activation の kokeWM の側の効果にする)は採らない。決定 10 のとおり群を変えるのはポリシーの命令だけで、`ActivateGroup` を `along` に入れれば答えと運命を共にする。
    - どの要求の答えにも同じ規則を当てる(`Manage`、`Binding`、`Activate`、段 3 の `Request::Toplevel`)。
    - 段 1 の接続は今の意味のまま(別の `Commands` はホスト自身の命令。ADR-018 の Codex の見直しの追記の 3)。SDK は段 1 では今のとおり別の `Commands` で、段 2 からは `along` で送る。H1 の SDK の公開 API(決定 16)では、答えと一緒に決めた命令を答えと組にして返す形にし、段の差は SDK の中で吸収する(B6-UD3 の SDK の変更はこの形に従う。m3-plan 5 章の H1)。
    - 試験(M4): 段 2 の接続の L2 の `commands_along_a_late_answer_are_dropped`、`commands_along_an_answer_of_another_kind_are_dropped`、`commands_along_an_activation_typing_holds_off_are_dropped`(どれも今の形では命令が当たるので赤)。待つ activation の `commands_along_a_locked_activation_wait_for_the_unlock`、`commands_along_a_waiting_activation_are_dropped_with_its_window`、`commands_along_a_waiting_activation_apply_after_commands_sent_meanwhile`(`KC/app/activation.rs` と `KC/app/policy.rs` の試験。C6-02)。段 1 の接続の `commands_sent_ahead_of_a_late_answer_still_apply` は緑のまま。C# の xunit: 段 2 で `TakeCommands` の命令が `Answer.along` に入り、別の `Commands` を送らない。

## 検討した代替案

- **別パッケージ `kokewm.policy.v2`(`proto/kokewm/policy/v2/`)**: C# の名前空間 `Koke.Policy.Wire.V2` が生まれ、SDK の公開の型(今は Wire.V1 の生成の型)と利用者のソースが壊れる。最初のフレーム(`Hello`)を、相手の版を知る前にどちらのパッケージで解くかを決められない(F13)。
- **1 つの「2」に全部を入れる**: M4 と M6 の kokeWM を見分けられない(決定 2)。
- **機能のビット(capabilities)の交渉**: 細かく選べるが、組み合わせの数だけ試験が要る。kokeWM とホストは 1 つの木で作り、段は直線に並ぶので、範囲で足りる。
- **完全一致のまま(ADR-018)**: パッケージの更新の後に起動し直したホストが古い kokeWM に切られ、20 秒に 5 回で GiveUp する。
- **消すフィールドを `reserved` にする**: 生成の型からフィールドが消え、利用者のソースが壊れる(14 章 A2)。deprecated にした。
- **丸ごとの World を送り続け、ポインタだけを比べる対象から外す**: ホストの世界に古いポインタが残る。ポインタを使う要求に付けるほうが意味が正しい。
- **kokeWM が `Hello` のときに自分で組を既定に戻す**: `Hello` からホストの最初の宣言までの間、組み込みの鍵が効く。ホストが Reset と宣言を 1 つの束で送る形にした。
- **手での退避と GiveUp の間も stand-in を続ける(ADR-018 の今の形)**: 決定 15 の理由。
- **群をポリシーだけのものにする(段 1 の `SetVisible` と札)**: kokeWM が群を知らないと vswitch、cube、expo を描けず、ext-workspace を出せない。
- **群を Reset と GiveUp で既定に戻す**: 隠れていた窓が一度に出る。FloatingPolicy は並べ替えない(ADR-018 決定 3)。
- **閉じるアニメーションをホストに聞く**: surface が消えた後に往復できない。
- **スナップの判定を移動の一歩ごとにポリシーに聞く**: 設計書 §6.11 の「毎フレームのものは宣言だけ」に反する。
- **カーソルの画像を宣言に埋め込む、世代ごとに送り直す**: 1 MiB の枠に収まらないことがあり、ホットリロードのたびに転送が要る。ハッシュで 1 回にした。
- **画像を別の経路(共有メモリ、fd を渡す)で送る**: 接続を 1 つに保つ。カーソルの画像は小さい(96 × 96 で 36 KiB)。
- **答えと一緒に決めた命令を、段 2 でもホスト自身の命令として当て続ける(ADR-018 の Codex の見直しの追記の 3)**: FloatingPolicy が断った activation でも、利用者の規則しだいで workspace の切り替えとフォーカスが起きる。**群の切り替えを、許された activation の kokeWM の側の効果にして付随の命令をなくす**: 決定 10 の「群を変えるのはポリシーの命令だけ」と食い違い、群でない付随の命令(`Raise`、ほかの窓の `SetVisible`)は残る。`along` で答えと運命を共にさせた(決定 20)。
- **`Request::Toplevel` に `ExportId` を出す**: 内部の型が契約に漏れる(ADR-007 の追記 M2)。

## 結果

- 良い点
  - v1 のホスト(M2 と M3 の C# のホスト)は、Z7b の後の kokeWM にそのまま通る。パッケージの更新の後の版ずれは、どちら向きでも 1 つ前の段まで話せる。
  - 利用者のソースは SDK の公開 API だけに依り、段が上がっても壊れない(決定 5、16)。
  - ポインタの動きで World を送り直さなくなり、送る量は変わったものに比例する。
  - 宣言の寿命が 1 つの表になり、ホットリロード、ホストの再起動、GiveUp、手での退避のどれでも、何が残り何が既定に戻るかが決まる。
  - M2 のスナップの逸脱が段 2 で閉じる。
  - 段 2 では、答えと一緒に決めた命令が答えと一緒に当たるか捨てられるので、捨てた答えの workspace の切り替えやフォーカスが当たらない(決定 20)。
  - 毎フレームのもの(アニメーション、スナップ、UI の役割、カーソル)は宣言だけで、C# は毎フレームの処理に関わらない(設計書 §6.11 のまま)。
- 悪い点・影響
  - kokeWM と SDK の両方に段ごとの枝が残る(段 1 の丸ごとの World とポインタ、段 1 の `SetVisible` と札の workspace)。ホストが 1 つ前の段を受けるには、M4 の SDK が群のない段 1 の workspace の道も持つ。
  - 列挙の値を 1 つ足すのも段を上げる変更になる(厳しい変換のため)。
  - 段の外の命令は断るだけで、ホストに知らせない(宣言の断りは `DeclarationsRefused` の案)。
  - handshake を凍結したので、区切りと 1 MiB の上限は変えられない。画像は 1 枚 1 MiB 未満に限られる。
  - Z7b より前の kokeWM は、最大が 1 のホストとしか話せない。
  - 手での退避でホストの鍵が既定に戻る(ADR-018 の振る舞いからの変更)。
  - Rust と C# の生成の型に deprecated の印が出て、変換と写しの所で許す必要がある。

## 追記: M3 の H1(2026-10-09、M3-0 の波 1b)

m3-plan の H1(C# だけ。kokeWM は変えていない)で、決定 16(SDK の公開 API)を入れ、決定 15 の段 1 の分(世代を替えるたびに `SetBindings` を必ず送る)と、決定 20 の H1 の分(答えと一緒に決めた命令を答えと組にして返す形)を入れた。形の細部は ADR-023 の決定 2–7。ここでは、この ADR の決定との照らし合わせと、決定から外れたところを書く。

1. **決定 16 のとおりにしたこと**: SDK は自前の型(`World`、`WindowInfo`、`OutputInfo`、`WindowId`、`Rect` などの record と、`Request`、`Reply`、`Event`、`Command` の閉じた record の階層)だけを公開する。xunit の `SdkApiTests` が、公開の型のシグネチャに Wire と Google.Protobuf の型がないこと(配列の要素と型引数も)を反射で見る。`[assembly: KokeSdkApi(1)]` を足した。選んだ段は `[PolicyEntry]` の `Create` が受ける `PolicyContext.ProtocolVersion` から読める。
2. **決定 16 から外れたところ**:
   - Wire は「SDK の内部」でなく、SDK の外にした。SDK は Koke.Policy.Wire も Google.Protobuf も参照せず(`SdkApiTests` の 2 本目が見る)、wire と SDK の型の写しはホストの `WireMapping`(internal)が持つ。写しは wire を話す側の仕事で、SDK の公開の型だけで書けるため。決定 16 の「SDK が段の差を吸収する」(差分の World を当てる、ポインタを写す、宣言の束、画像を 1 回)は、段 2 からこの写しの層(ホスト)で行う。利用者から見れば同じ(`IPolicy` に丸ごとの World が来る)。
   - そのため、利用者のソースのコンパイルの参照に Wire と Google.Protobuf を入れない(m3-plan 3 の 30 からの違い。ADR-023 決定 10)。
3. **決定 20 の H1 の分**: `IPolicy.Decide` は `Decision(Reply, Along)` を返し、M2 の `TakeCommands()` はなくした。段 1 ではホストが `Along` を今のとおり答えの直前の別の `Commands` で送る(ADR-018 の Codex の見直しの追記の 3 の意味のまま。`Decision` の doc に書いた)。段 2 の `Answer.along` は M4。
4. **決定 15 の段 1 の分**: 世代を差し替えるたびに、ホストは新しい世代のバインドの宣言を必ず送る(宣言がなければ空の `SetBindings`)。最初の世代は今のとおり(宣言しなければ kokeWM のバインドを保つ)。古い世代の押下は、`CallbackId` の上位 16 ビットの世代でホストが見分け、空の命令で答える(kokeWM は変えない。ADR-023 決定 6)。世代の番号はホストのプロセスごとに 0 から数え、差し替えないホストの宣言は M2 と同じ番号になる。
5. **まだしていないこと**: 選んだ段にない機能の宣言を送らずに WARN を出すこと(決定 16 の 3 つ目)は、段 1 の SDK に段 2 の宣言がないので、段 2 の SDK(M4)で入れる。H1 の削る順(m3-plan 2.4)は使わなかった(切り離しは入った)。
6. **行の参照の動き**: 決定 2 の「段 1 の SDK は知らない種類の要求に空の命令で答える(`CS/Koke.Policy.Sdk/PolicyBuilder.cs:275-277`)」は、H1 でホストの `CS/Koke.Policy.Host/GenerationalPolicy.cs` の `Decide` に移った(知らない種類は SDK の型に写せないので SDK に渡さない。wire の振る舞いは同じ)。決定 20 と背景の `CS/Koke.Policy.Host/PolicySession.cs:62-64`(答えの前の別の `Commands`)も `GenerationalPolicy.Decide` に移った。背景の「SDK の公開の型は Wire.V1 の生成の型」は H1 の前の状態。
7. **確定の条件**: 決定 16 は、K2 の雛形(`~/.config/kokewm/policy/` に写す `Default.cs` と IDE の csproj)がこの API で書かれ、M3 の完了で照らしてから確定する(ステータスのとおり)。

## 追記: M3 の Z7b(2026-10-10、M3 の波 3)

m3-plan の Z7b で、決定 3 と 4(凍結した handshake の形と版の範囲)を Rust と C# の両側に入れた。形と選び方は決定のとおりで、外れたところはない。

1. **スキーマ**: `PROTO` の `Hello` に `uint32 min_version = 3` を足し(注は `policy-v2-proto-sketch.md` の 3 章の案のまま)、`Hello` と `Welcome` の注に「どの段でも凍結」を書いた。prost の生成物(`KP/wire/kokewm.policy.v1.rs`)と C# の生成物(`CS/Koke.Policy.Wire/Generated/Policy.g.cs`)を作り直した。契約の DTO `Hello` に `min_version: u32` を足した(0 は「送らない」= `protocol_version` と同じ。ADR-018 決定 1 の同じ形と、`..` なしの変換)。番号は案のとおり 3 で、`protoc` 36.1 と prost-build 0.14.4 に通した。
2. **kokeWM**(`KP/session.rs`): 範囲の型 `Versions`(`new(lowest, highest)` は空と 0 を断る、`of_hello`、`highest_shared`)と、kokeWM の範囲 `PROTOCOL_VERSIONS`(決定 4 の表の M3 の [1, 1])を足した。`PROTOCOL_VERSION` は「話せる最大」(`PROTOCOL_VERSIONS.highest()`)として残した(試験と偽のホストが今の版の `Hello` を作るのに使う)。`Arbiter::hello` は重なりの最大を `Welcome` で返し、選んだ段を `Arbiter::version()` で読める形に持つ(接続が終われば `None`)。重ならなければ `SessionError::Version { theirs, ours }`(どちらも `Versions`)、`protocol_version` が 0 か `min_version` が上なら `SessionError::NoVersions`。どちらも今の「違う版」と同じく切る(`Remote` の WARN に両方が出る)。`Arbiter::speaking(versions)` は範囲を渡して作る(試験と、M4 で範囲を広げるとき)。`Remote` は hello の INFO に選んだ段を出す。適合の試験の偽の kokeWM(`crates/koke-policy/tests/conformance/host.rs`)も同じ選び方で `Welcome` を返す。
3. **C# のホスト**(`CS/Koke.Policy.Host/PolicySession.cs`): 範囲の型 `ProtocolVersions(Lowest, Highest)` と、ホストの範囲 `PolicySession.Speaks`(`MinProtocolVersion` = `ProtocolVersion` = 1)。`Hello` に `ProtocolVersion` = 最大と `MinVersion` = 最小を載せる(段 1 だけのホストも `MinVersion` = 1 を送る。送らないのと同じ意味)。`Welcome.ProtocolVersion` の完全一致の検査を「範囲にあるか」に改めた。外なら今と同じく `SessionException` で終了コード 1。選んだ段は今のとおり `PolicyContext.ProtocolVersion` でポリシーに届く。セッションは範囲を構築子で受け(既定は `Speaks`)、試験が別の範囲を渡す。
4. **試験**: proptest `the_chosen_version_is_the_highest_both_speak`(どの kokeWM の範囲とどの `Hello` の組でも、`Welcome` の段は両方の範囲にある最大か、なければ `NoVersions` か `Version` で切る)、`a_host_that_also_speaks_newer_versions_is_welcomed_with_ours`(赤の記録は git の外の `target/m3/wave3a/red/Z7b-rust-range/`)、`a_version_1_host_is_welcomed_with_version_1`(M2 のホストは `min_version` を送らない)、`a_hello_that_names_no_versions_is_refused`。kokewm-core の偽のホストと試験の `Hello` はどれも `min_version: 0`(v1 のホストの形)で、`Remote` と `app::policy` の試験がそのまま通る。C# の xunit: `HelloSaysTheHighestAndTheLowestVersionTheHostSpeaks`、`AWelcomeWithAnyVersionTheHostSpeaksStartsThePolicyAtIt`(1–3 のホストに 1、2、3)、`AWelcomeWithAVersionTheHostDoesNotSpeakEndsTheSession`(2–3 のホストに 0、1、4)、`TheHostSpeaksVersion1`。v1 のホストの e2e は `check-cs.sh` の `the_csharp_default_host_serves_a_session`(Default と Launcher)と適合の試験のまま。
5. **しなかったこと**: 決定 1 の「互換の検査(案。Z7b)」(出した段ごとの descriptor の記録を `proto/kokewm/policy/v1/frozen/` にコミットして比べる)は入れていない。Z7b の行(m3-plan 5 章)の条件にない案で、段 2 の足し算が始まる M4 の始めまでに入れれば足りるため(段 1 の中身は今、生成物の比べ(`tests/generated.rs`、`check-cs.sh` の 1)と、`..` なしの変換で守られている)。

## 追記: M4 の波 1 の V(2026-10-10、段 2 の型と純粋な関数と C# のホストの部分 1)

m4-plan 5 章の V1 と V2–V6 の型、変換、照らし、束の純関数、wire の見本と、V7 の 1(C# のホスト)を入れた。app の結線(`Remote` の差分、宣言の組、群、区域、決定 20 の当て)は波 2。正は `docs/design/m4-stage2-freeze.md`(凍結の候補 V8 でこの ADR に移す)で、そこから外れたところと決めたところを書く。

1. **番号**: 凍結の表(freeze 2 章)の番号を `protoc` 36.1 の記述子で 1 つずつ確かめた(全部が表のとおり。`[deprecated = true]` は `World.pointer` だけ)。prost-build 0.14.4 と C# の生成物を作り直した。prost は `World.pointer` に `#[deprecated]` を付け、prost-derive の生成した `Message` の実装は警告を出さない(警告は使う所だけに出た。決定 5 の確かめ)。Rust は `wire::convert` の World の変換 2 つだけに `#[allow(deprecated)]`、C# は `Obsolete`(CS0612)を `WireMapping` の段 1 の写しと、段 1 の World を作る `Warmup` と試験の 3 か所だけで `#pragma` で許した。
2. **契約の形**(決定 5–11、20): 送らないことに意味のあるフィールドは `Option`(`World.pointer`、要求と `InteractiveStarted` の `pointer`、`Activate.token` と `source`(0 は段 1 の要求の「なし」で、CLIENT とは読まない)、遷移、`ManageReply.group`)。`WorldDelta` の包みは `Option<…>`、フォーカスの包みは `Option<Option<PolicyWindowId>>`(空の包みと包みなしを分ける)。`Effect::Unspecified` は契約の列挙で唯一 0 を受ける(freeze 3 の J-657)。`Answer.along` は `Vec` で、空は wire に書かない(段 1 のホストと同じバイト)。`SnapZone.outputs` は `Vec<HeadIdentity>` で、空は `OutputSelector` を書かない(どちらも全部の出力)。`World.windows` は ID の順(kokeWM の `Snapshot` の順。差分を当てた世界も同じ順になるよう、`.proto` の注に書いた)。`Command::version()` は命令の段(遷移を持つ `Place`、`SetState`、`SetMinimized` は段 2)。
3. **照らし**(決定 17、freeze 6、7.4): `check::command` と `check::manage` は形を変えず、一部を断ったものを `Checked::refused()`(`RefusedPart { item, why }`)で返す。宣言の項目の断りは `declarations_refused` で `RefusedDeclaration` に、命令と答えの遷移と答えの未知の群の断りは呼び手のログだけ。決めたこと: (a) 上限の後ろの項目は宣言の中の位置で断る(256 番目からの規則など。先に断った項目は数に入る)、(b) 遷移を断った規則は `Effect::Unspecified` にして残す(前から見て最初に合う規則のまま、config の列へ。freeze 6 の「指定なしとして次の列へ」)、app_id が長い規則は丸ごと断る、(c) 群のセルの重なりは同じ `output`(等しい `HeadIdentity` か、どちらもなし)の中だけ、格子は列と行の添字が 64 未満、(d) 割合の矩形は各値を 0–1 に別々にクランプし、幅か高さが 0 になれば区域を断る、(e) `ActivateGroup` は世界の出力と、その出力のモニタの群(`GroupDecl.output` の空でないフィールドが合うか、なし)だけ、(f) `ManageReply` の未知の群はその群だけを外す(配置は断らない)。段の外の命令は `check::version` で断る。
4. **束**(決定 15、freeze 7.5): `bundle::check(commands, world, version)` は、計画の `Staged { world, declared }` の代わりに、束の前の命令(`DeclareGroups`、`SetGroup`、`ActivateGroup`)を写した `World` の写しで次の命令を照らす(群は `World.groups` にあるので、照らす関数の形を変えずに済む)。宣言は `Declared`(組ごとの `Setting::{Kept, Builtin, Declared}` と群)に畳み、命令は順に残し、群の移り(`groups::moves`)は束の後の写しで 1 回だけ出す。群の移りには freeze 7.1 の 2 行に足して、群のない出力にその出力の群が宣言されたら最初の群を今の群にする規則を入れた(「`OutputInfo.active_group` がない = その出力に群が宣言されていない」を保つため)。
5. **差分**(決定 6): `delta::diff`、`delta::apply`、`delta::is_empty` と、ホストの側の規則 `delta::Replica`(合わない差分で `Resync` を 1 回、丸ごとの World まで差分を捨てる、`Welcome` で忘れる)。`apply` は base の違い、同じ窓の更新と削除、世界にない窓の削除、同じ窓の 2 度を `DeltaError` で断る。ポインタは運ばない(`apply` は持っていたポインタを残す)。C# の `WorldReplica` が同じ規則と同じ断りの名前を持ち、知らない列挙の値(`BadEnum`)と ID や矩形のない窓(`Missing`)も断る(Rust の側はこれらを読みの誤りとして `Replica::unreadable` で同じに扱う)。
6. **wire の見本**(freeze 8): `.frames` は JSON の枠から C# の試験(`Tier2FixtureTests`。Google.Protobuf の JSON の読みと `WriteDelimitedTo`)が作り(`KOKE_REGEN=1`)、ゲートのたびに同じバイトかを見る。最初は Python の protobuf 7.36(記述子は同じ `protoc` の出力)で作り、C# の作るバイトと全部同じだった。freeze の「手で作った枠は `"handmade": true`」は使わず、流れの途中で終わる見本は `"cut"`(末尾から落とすバイト数)で JSON から作る。「to_policy と from_policy」の 2 つの見本は向きごとに 2 つのファイル(`unknown-enum-to-policy` と `-from-policy`、`resync-twice-to-policy` と `-from-policy`)にした。期待の形(ホストの持つ世界の要約、`follow`、`refused`、読んだ種類、遷移の照らし)は `crates/koke-policy/tests/tier2_fixtures.rs` の頭に書いた。1 MiB の見本の作り方は窓 1924、題 512 バイト、最後の窓の題 627 と 628 バイトで、本体がちょうど 1,048,576 と 1,048,577 バイトになる(両側が SHA-256 を照らす)。
7. **版の範囲**: kokeWM の `PROTOCOL_VERSIONS` とホストの `PolicySession.Speaks` は [1, 1] のまま(決定 4 の表の M4 の [1, 2] は、app の結線(波 2)と SDK の段 2(V7 の 2)の後に上げる。上げる前に [1, 2] を言うと、段 2 を選んだ相手に段 2 の振る舞いを約束してしまうため)。その間 kokeWM の app は段 2 の命令を `check::version` で断り、`Resync` と `Answer.along` は使わない。ホストは段 2 を選ばれれば部分 1 の振る舞い(差分、Resync、Reset の束、`along`)で話す(試験は範囲を構築子で渡す)。
8. **C# のホストの部分 1**(決定 16 のうちホストの写しの分): `TierGate` は選んだ段にない命令を送らず、段 1 の命令の遷移は外して命令は送る(kokeWM は遷移を持つ段 1 の命令を丸ごと断るので、配置だけでも届くほうがよい)、答えの段 2 の部分(`ManageReply.open`、`group`、`ActivateGroupReply`)も送らず、種類ごとに 1 回ログに書く。段 2 では世代の始まり(最初の接続と差し替え)に `ResetDeclarations`、群の宣言(世代が宣言しなければ空の `DeclareGroups`。前の世代の群を残さないため)、世代の命令を 1 つの `Commands` で送り、答えと一緒の命令は `Answer.along` に入れる。SDK の世界のポインタは、段 2 ではポインタを運んだ最後の要求(`Manage`、`Binding`)か事象(`InteractiveStarted`)のもの。
9. **FloatingPolicy**: 新しい窓の出力は要求のポインタ(段 1 は World のポインタ)、`ActivationSource` が OVERVIEW か SWITCHER の activation は許す(ユーザー自身の選び)、`ActivateGroup` の要求はいつも許し遷移は指定なし(freeze 7.2)。

## 追記: M4 の波 2(2026-10-11、段 2 の app の結線、wm の群とスナップの区域、C# の SDK の部分 2)

m4-plan 5 章の V1–V3、V6 の app の結線、V4 → V5 の wm の側、V7 の部分 2 を入れた(作業者 VW。判断の記録 J-781 から)。決定と `docs/design/m4-stage2-freeze.md` に照らした結果と、決めた細部:

1. **版**(決定 4): kokeWM の `PROTOCOL_VERSIONS` とホストの `PolicySession.Speaks` は [1, 2]。kokeWM は段 2 の形でメッセージを作り、`koke_policy::tier::outgoing` が選んだ段の形にする(freeze 5 の表)。段 1 の World は群を外し、群が隠す窓を `hidden_by_policy` で見せる(段 1 のホストへの最初の World が、app が群を写した後の World と同じになる。J-782)。段にない要求(段 1 の `ActivateGroup`)は送らず、その場で FloatingPolicy が答える(`PolicyPort::takes`。期限の数え落としにならない)。ホストは段 2 を選ばれたら Welcome の後の丸ごとの World を待ってから世代を始める(始めの宣言が世界の群とモニタに依る。J-807)。
2. **決定 6、7**: 段 2 は `delta::diff` の差分で、比べる世界はポインタを持たない(ポインタだけの動きは何も送らない)。`Resync` にはいつも丸ごとの World。要求(`Manage`、`Binding`)と `InteractiveStarted` は app がいつもポインタを付け、段 1 では外す。
3. **決定 10**: 群の状態は `wm::groups`(窓の群、出力ごとの今の群、出力、見え方の規則)。窓の出力は wm の「いちばん重なる出力」(同じなら後の出力。SDK と同じ)で、World の `WindowInfo.output` もこれ。群で見えなくなったフォーカスは束の終わりに次の見える窓へ(束の途中の状態で決めない。J-797)。例外の表の行は: `ManageReply.group` は置くときに、ないときは map したときに出力の今の群(J-799)、ドラッグの間は見せる、別の出力に落とせば落とした出力の今の群(J-800)、出力の表が変わるたびに群の移り(J-729 の「群が宣言された出力に最初の群」)、段 1 のホストの Welcome で群を `hidden_by_policy` に移して消す。許した activation が群に隠れた窓に当たると、kokeWM がその窓の出力を窓の群にする(`WmOp::ShowGroupOf`。`hidden_by_policy` を見せるのと同じ kokeWM の側の振る舞い。ホストの `along` が先に切り替えていれば何もしない。J-798)。
   - 注(2026-11-16、M7 の普段使いの直し 1 の HOTPLUG。J-798 の改め、J-8044): `ShowGroupOf` は、窓の群をその出力が見せてよいとき(`Groups::may_show`: 出力のモニタの群か、どの出力のものでもない群か、迷子の群)だけ出力を切り替える。接続中の別のモニタの群なら、窓が出力の今の群に入り(出力の群は変えない)、ポリシーには `WindowChanged`(reason CLIENT)で知らせる(7.1 の表の追記の行)。
4. **決定 11**: 区域の当たりは `wm::snap::zone_at`(角が縁より先、その中は宣言の順。角は縁の帯のうち隣の縁から `corner` の内。`inner_edges` でない縁は先に別の出力があれば当たらない。J-803)。半分などの結果は大きさの状態 Normal のまま置き、xdg の `tiled_*` を送り、次の移動で最大化と同じく元の大きさに戻る(wm の `snapped`。ポリシーの `Place`、`SetState`、リサイズ、最大化と fullscreen で外れる。J-804)。`WindowChanged.snap_zone` は最大化の区域でも付ける(組み込みの区域は 0。J-805)。区域の `transition` は落としたときに選ぶ。
5. **決定 15**: 宣言の組の持ち主は `app::policy::declarations`(バインド、規則、区域。群は wm)。手での退避は組み込みの組にし、ホストの組と退避の間の束の宣言を取っておいて戻すときに宣言し直す(退避の間の答えは捨て、知らせない)。GiveUp は Supervisor の `ServiceHost::service_given_up` から組み込みの組(群は保つ)。段 1 の接続は規則と区域を組み込みに。
6. **決定 17**: 束は `bundle::check` で照らして 1 つの `apply_batch` で当てる。段の外の命令は命令の種類ごとに 1 回 WARN(kokeWM の起動の間で 1 回。J-787)。`DeclarationsRefused` は断った項目があるときだけ送る(`BindingsRefused` と違い、空は送らない。J-788)。
7. **決定 20**: 答えと一緒の命令は答えを当てるときに先に、同じ束で(binding の答えの命令の前、manage の配置の前、activation と 1 つの束、`ActivateGroup` の切り替えの前)。捨てるのは期限の後、種類の違う答え、去った窓への答え、kokeWM の打ち鍵の規則で止めた activation、置き換えた待ちの activation、待つ間に窓が去った activation、答えの前に群か出力が消えた群の切り替え(許しも断りも。along は当てない。J-822)で、ホストに `AnswerDropped { seq }`(ホストの番号。手での退避の間は知らせない)。断った activation の `along` は当てる(答えは取ったため。J-819)。赤の試験 6 本(freeze 7.7)は `app::policy::tests::tier2`。
8. **決定 8、9 の結線**: 命令と答えと区域の遷移は `bridge` で kokeWM の型(`app::transitions`)に写し、変化の前に `Effect::Transition` で選びを置く。規則の表の列は `State::transition_by_rules`。fx(N3)がこれを取る結線は統合に残る(J-792、J-793)。
9. **決定 16(C#)**: `KokeSdkApi(2)`。既存の record に位置の引数は足さず、段 2 のものは `init` の性質と新しい型。`PolicyBuilder(PolicyContext)` は選ばれた段で作り、段 1 の builder は段 2 の宣言を送らず 1 行書く(ホストの `TierGate` の WARN の前に。J-808)。`Workspaces` は段 2 で群(`GroupWorkspaces`。id はモニタの指紋とセル、段 1 の札も付ける、群のない世界では札から作り直し、段 1 が隠した窓を見せる。J-809)。既定のポリシーは段 2 で Wayfire の区域を宣言し、アニメーションは宣言しない(config.toml の既定が WF の値で、宣言すると利用者の config の変更が効かなくなる。J-810)。

開いた項: fx(N3)と概観(N5)の結線(`Transitions::take`、`ask_group_switch` の呼び手)、U1 の方向のフォーカス(波 3)、E10 の区域の既定の詰め(波 3)、V8 の凍結の候補と互換の行列(段 2 の適合の見本を含む)、J-757 の 1 MiB。

## 追記: CP-M4-1 の H3-2 の直し(2026-10-11、CP-M4-2 の直しの波)

決定 10 と 15(freeze 7.1、7.5)の束の群の移りで、消えた群の窓の行き先を束の前の出力で決めていた(CP-M4-1 の H3-2)。同じ束で窓を別の出力へ `Place` し、元の群を宣言から消すと、窓は置いた出力にいて元の出力の今の群に入り、見えなくなった。Codex の答えの推す向き(束の `Place` を写しの世界に当ててから移りを出す。仕分けの (a) の中身を、トレイトなしで)を入れた(J-915)。仕分けの推した (b)(app が当てた後の出力で決める)は、大きさの変わる `Place` が commit まで待つ間に移りを当てるので直らない(J-923)。

1. **束**: `bundle::check` は照らした `Place` を写しの世界に当てる(矩形、出力、home を外す)。出力は `groups::output_of`(いちばん重なる出力、同じなら後の出力、重ならなければなし)で、wm の `wm::groups` と SDK の `OutputOf` と同じ規則。`groups::moves` と `GroupMove` の形は変えず、app の結線もそのまま。
   - 注(2026-11-18、M7 の普段使いの直し 2(家)。出典 U の U1 と Q2。Q2 の規則は出典 A): 写しの世界の `Place` が home を外すのは、窓が home の画面(`HeadIdentity::is_same_monitor`)の出力の上か、置く前にいた出力と別の出力の上に置かれた時だけ(`contract::Home::kept_by_place`。kokeWM の `wm::Windows` と SDK の `Changes.Place` と同じ規則)。段 1 の面 `WindowInfo.home` の文書の意味の変更(寿命と `home.rect` の読み方。下の 7.1 の rehome の行の注)。wire、proto のコメント、凍結の行は変えない。
2. **大きさ**: 写しの矩形は `Place` の矩形(照らした後)で、wm がすぐ持つ矩形ではない。大きさの変わる `Place` は wm では位置ごとクライアントの commit(最長 100 ms。`app::arrange`)を待つので、置いた後の出力は `Place` の矩形で決まる(J-916)。
3. **試験**: L0 `a_window_placed_away_from_a_group_declared_away_goes_where_it_is_placed`(両方の順)、`a_window_placed_past_the_outputs_goes_where_the_check_keeps_it`、`a_window_is_on_the_output_it_overlaps_most`。L2 `a_window_placed_on_another_output_as_its_group_goes_is_shown_there`(2 つの出力、大きさの変わる `Place` と群の削除の束、commit の後に見える)。

## 追記: M4 の段 2(凍結の候補。2026-10-14、M4 の波 4 の V8)

m4-plan 5 章の V8 で、段 2(決定 5–11、15、17、20)を凍結の候補にした。段 2 の案(`docs/design/m4-stage2-freeze.md`)の 1–7 章と 10 章を、同じ番号(S1–S7、S10)でここに移した(その文書の見出しは指し示しとして残る。コードの注の「m4-stage2-freeze 7.2」などはそこからここへ来る。J-1054)。8 章(wire の見本)と 9 章(凍結と互換の試験)はその文書に残る。波 1 と波 2 の実装で決めた細部は上の 2 つの追記のまま。最後の凍結は再関門 R の後(m4-plan 7.4)。凍結の候補の後に段 2 の面に足すものが見つかったら、足す前にユーザーに聞く(m4-plan 2.3)。

### S1. 版

- 段 2 のホストは `Hello { protocol_version = 2, min_version = 1 }` を送り、kokeWM の範囲は [1, 2](決定 4 の表の M4)。kokeWM は段 1 のホストを M4 の終わりまで受ける。M6 の下限は M5a の計画で決めた(J-273)。
- 選んだ段の外のものは、送り手が送らず、kokeWM は解けても `check` で断る(種類ごとに 1 回 WARN。決定 2)。
- 追記(2026-10-14、V8。CP-M4-2 の K4-6): kokeWM は受け手の側でも段 1 のセッションの段 2 の部分を断る。段 1 のホストの答えの `Answer.along`、`ManageReply.open` と `group` は外し(種類ごとに 1 回 WARN。命令の版の断りと同じ行 `refusing a command of a later version`、`command` は `Answer.along`、`ManageReply.open`、`ManageReply.group`)、答えの残り(配置、許し)は当てる(`app::policy` の `within_version`。J-1070)。

### S2. 凍結の表(段 2 で足すもの)

「なければ」は、そのフィールドを送らないときの意味。凍結するのは番号、名前、型、oneof の所属、列挙の値と、この表の意味。

| 場所 | 番号 | 型 | 意味(なければ) | 決定、出どころ |
|---|---|---|---|---|
| `World.pointer` | 7 | 既存。`[deprecated = true]` | 段 1 の接続でだけ送る。段 2 は送らない | 決定 5、7 |
| `World.groups` | 8 | repeated `GroupDecl` | 宣言された群(宣言の順) | 決定 10 |
| `WindowInfo.group` | 12 | `GroupId` | 群なし(その出力のどの群とも見える) | 決定 10 |
| `OutputInfo.active_group` | 7 | `GroupId` | その出力に群が宣言されていない | 決定 10 |
| `Manage.pointer` | 3 | `Point` | 段 1(`World.pointer` が持つ) | 決定 7 |
| `Binding.pointer` | 2 | `Point` | 段 1 | 決定 7 |
| `InteractiveStarted.pointer` | 3 | `Point` | 段 1 | 決定 7 |
| `Activate.token` | 2 | 既存 `ActivationToken` | 段 2: 出どころが CLIENT でない(段 1 はいつも送る) | 決定 7 の足し(新) |
| `Activate.source` | 3 | `ActivationSource` | 段 1(出どころは CLIENT) | 新。J-154 |
| `WindowChanged.snap_zone` | 3 | `SnapZoneId` | 区域に落ちなかった(reason INTERACTIVE のときだけ意味を持つ) | 決定 11。採る(V5) |
| `ManageReply.open` | 7 | `AnimationSpec` | 指定なし(遷移の規則の表の次の列へ) | 決定 8 の改め |
| `ManageReply.group` | 8 | `GroupId` | 置いた出力の今の群 | 決定 10 |
| `Place.transition`、`SetState.transition`、`SetMinimized.transition` | 3 | `AnimationSpec` | 指定なし | 決定 8 の改め |
| `AnimationSpec` の `effect`、`duration_ms`、`curve` | 1、2、3 | `Effect`、uint32、`Curve` | curve: linear | 決定 8 |
| `AnimationSpec.params`(oneof)の `zoom`、`slide`、`squeezimize` | 4、5、6 | `ZoomParams`、`SlideParams`、`SqueezimizeParams` | config.toml の既定のパラメータ | 新。3 の 24 |
| `SnapZone.transition` | 5 | `AnimationSpec` | 指定なし(既定は即時) | 新。J-156 |
| `SnapTrigger.inner_edges` | 4 | bool | 偽: 縁の向こうに別の出力があればスナップしない(今の規則) | 新。J-155 |
| `Request.activate_group` | 7 | `ActivateGroupRequest` | —(6 は段 3 の `toplevel` に取ってある) | 新。J-157 |
| `Reply.activate_group` | 4 | `ActivateGroupReply` | — | 新。J-157 |
| `Answer.along` | 3 | `Commands` | 答えと一緒の命令はない | 決定 20 |
| `Event.declarations_refused` | 11 | `DeclarationsRefused` | — | 決定 17。採る |
| `Event.answer_dropped` | 12 | `AnswerDropped` | — | 決定 20。採る |
| `Command.reset_declarations` | 13 | `Empty` | — | 決定 15 |
| `Command.set_animation_rules` | 14 | `SetAnimationRules` | — | 決定 9 |
| `Command.declare_snap_zones` | 15 | `DeclareSnapZones` | — | 決定 11 |
| `Command.declare_groups` | 16 | `DeclareGroups` | — | 決定 10 |
| `Command.set_group` | 17 | `SetGroup` | — | 決定 10 |
| `Command.activate_group` | 18 | `ActivateGroup` | — | 決定 10 |
| `ToPolicy.world_delta` | 6 | `WorldDelta` | — | 決定 6 |
| `FromPolicy.resync` | 5 | `Empty` | — | 決定 6 |

- 段 2 の新しいメッセージ(スケッチの 2 章の一覧に、この案の 6 つを足す): `WorldDelta`、`OutputsUpdate`、`StackUpdate`、`FocusUpdate`、`KeyboardOwnerUpdate`、`GroupsUpdate`、`AnimationSpec`、`Curve`、`Spring`、`CubicBezier`、`Lut`、`ZoomParams`(新)、`SlideParams`(新)、`SqueezimizeParams`(新)、`WindowMatch`、`AnimationRule`、`SetAnimationRules`、`GroupId`、`GridCell`、`GroupDecl`、`DeclareGroups`、`SetGroup`、`ActivateGroup`、`ActivateGroupRequest`(新)、`ActivateGroupReply`(新)、`SnapZoneId`、`OutputSelector`、`SnapTrigger`、`FractionRect`、`SnapResult`、`SnapZone`、`DeclareSnapZones`、`RefusedDeclaration`、`DeclarationsRefused`、`AnswerDropped`。
- 段 2 で足さないもの: `Command` の 19 と 100–101、`Request` の 6、`FromPolicy` の 6、`Event` の 100(段 3)。`Command` の次の空きは 20、`FromPolicy` は 7(m4-plan 4.6)。段 2 で新しい命令は足していない。

### S3. 列挙の値(凍結)

| 列挙 | 値 |
|---|---|
| `Effect` | 0 `EFFECT_UNSPECIFIED`(**受ける**。「指定なし」)、1 `EFFECT_NONE`(即時)、2 `EFFECT_FADE`、3 `EFFECT_ZOOM`、4 `EFFECT_ZAP`、5 `EFFECT_SQUEEZIMIZE`、6 `EFFECT_SLIDE`、7 `EFFECT_CROSSFADE` |
| `AnimationTrigger` | 0 UNSPECIFIED、1 `CLOSE`(窓の surface が消えた)、2 `MINIMIZE`(クライアントの最小化の求め)、3 `STATE`(クライアントの最大化と fullscreen の求め) |
| `WindowRole` | 0 UNSPECIFIED、1 `NORMAL`、2 `DIALOG`(`WindowInfo.parent` のある窓) |
| `SnapEdge` | 0 UNSPECIFIED、1 TOP、2 BOTTOM、3 LEFT、4 RIGHT、5 TOP_LEFT、6 TOP_RIGHT、7 BOTTOM_LEFT、8 BOTTOM_RIGHT |
| `GroupSwitchCause`(新) | 0 UNSPECIFIED、1 `EXPO`、2 `CUBE`、3 `EXT_WORKSPACE`(M6 で使う。凍結の後に足せないので段 2 に入れる)、4 `BUILTIN`(kokeWM の設定のバインドの切り替え) |
| `ActivationSource`(新) | 0 UNSPECIFIED、1 `CLIENT`(xdg-activation の token)、2 `OVERVIEW`(expo で選んだ)、3 `SWITCHER`(Alt+Tab、Alt+Esc で選んだ) |
| `DeclarationKind` | 0 UNSPECIFIED、1 `ANIMATION_RULE`、2 `SNAP_ZONE`、3 `GROUP`(4–6 の CURSOR、IMAGE、UI は段 3 で足す。`frozen/tier2.binpb` には入らない) |

- **`Effect` の 0 は例外**(judgment-log J-657): `.proto` の頭の注の「列挙の 0 は UNSPECIFIED で送らない。持つメッセージは断る」に、「`AnimationSpec.effect` の 0 は『指定なし』として受ける」を足す。proto3 の既定の値なので、SDK の `Unspecified` は `AnimationSpec` を送らないか effect 0 で送り、どちらも同じ意味(遷移の規則の表の次の列へ)。`EFFECT_NONE`(1)は明示の即時(12 の 6。J-152)。
- 知らない列挙の値は今までどおり厳しい変換で `BadEnum`(その FromPolicy を丸ごと捨てる)。

### S4. `.proto` の足し

段 2 で足したメッセージ、フィールド、列挙(スケッチの 4 章と、凍結の案の 4 章で足した `ZoomParams`、`SlideParams`、`SqueezimizeParams`、`AnimationSpec.params`、`AnimationTrigger` の MINIMIZE と STATE、`SnapTrigger.inner_edges`、`SnapZone.transition`、`ActivationSource`、`Activate.source`、`GroupSwitchCause`、`ActivateGroupRequest`、`ActivateGroupReply`、`Request.activate_group`、`Reply.activate_group`)は `PROTO` にあり、凍結の候補の形は `proto/kokewm/policy/v1/frozen/tier2.binpb`(S12)。注の文は `PROTO` が正。

- 段 1 の接続では、概観と switcher で選んだ窓を `Activate { id, token { from_focused: true } }` で聞く(段 1 の `Workspaces` が窓の workspace へ切り替える道をそのまま通る)。段 1 の接続には群がないので、`ActivateGroupRequest` は出さない。
- `GroupSwitchCause.BUILTIN` を段 2 で使う所は M4 にない(FloatingPolicy の間はその場で許し、聞かない)。凍結の後に値を足せないので入れてある。

### S5. 段ごとの送り分け(スケッチの 6 章に足す)

| もの | 段 1 | 段 2 |
|---|---|---|
| `Welcome` の後の丸ごとの `World` | 送る | 送る |
| 変わった世界(要求と事象の前) | 丸ごとの `World` | `WorldDelta` |
| `World.pointer` | 送る | 送らない |
| `Manage`、`Binding`、`InteractiveStarted` の `pointer` | 送らない | 送る |
| `World.groups`、`WindowInfo.group`、`OutputInfo.active_group` | 送らない | 送る |
| `Activate.source`(と CLIENT でないときの `token` の省き) | 送らない | 送る |
| `Request.activate_group` | 送らない | 送る |
| `Event.declarations_refused`、`Event.answer_dropped`、`WindowChanged.snap_zone` | 送らない | 送る |
| ホストの `Answer.along`(段 1 は答えの前の別の `Commands`) | 送らない | 送る |
| ホストの `Resync`、段 2 の命令、`Reply.activate_group`、`AnimationSpec` を持つフィールド | 送らない | 送る |
| 題と app_id の上限(6 章) | 当てる | 当てる |

### S6. 上限(決定 17。スケッチの 7 章を改める)

| もの | 上限 | 越えたら |
|---|---|---|
| `WindowInfo.title`、`ManageHints.title` | 512 バイト(段によらず。PR-16) | UTF-8 の文字の境で切って送る |
| `WindowInfo.app_id`、`ManageHints.app_id` | 255 バイト(段によらず) | 同じ |
| `AnimationSpec.duration_ms` | 5000 | クランプ |
| `Lut.values` | 2–64 個、どれも有限 | その指定を断る |
| `CubicBezier` | x1、x2 は 0–1、y は有限 | x はクランプ、非有限は断る |
| `Spring` | 正で有限 | 断る |
| `ZoomParams.from_scale` | 0 より大きく 1 以下 | 0 以下と非有限は断る、1 を越えれば 1 |
| `SlideParams.gap_px` | 0–1000 | クランプ |
| `SqueezimizeParams.target` | 有限、幅と高さが 0 以上 | 断る |
| `SetAnimationRules.rules` | 256 | 後ろを断る |
| `WindowMatch.app_id`、`GroupDecl.name` | 256 バイト(`MAX_TAG` と同じ) | その項目を断る |
| `DeclareSnapZones.zones` | 64 | 後ろを断る |
| `SnapTrigger.depth`、`corner` | 0–1000、0–4000 論理 px | クランプ |
| `FractionRect` | 各 0–1、幅と高さが 0 より大きい | クランプ。幅か高さが 0 ならその区域を断る |
| `DeclareGroups.groups` | 256 | 後ろを断る |
| `GridCell` | 列と行 64 まで | その群を断る |

- どの数も NaN と無限は断る。未知の ID(窓、出力、群、区域)を名指すものは無視する(ADR-018 決定 8 と同じ原則)。
- **断った指定の扱いを改める**: スケッチの「その指定を断る(動かさない)」は、遷移の規則の表(7.3)の形に合わせ、「その遷移の項目を断り、遷移は指定なしとして次の列へ進む」にする。宣言(`SetAnimationRules`、`DeclareSnapZones`)の中なら `DeclarationsRefused` で知らせ、命令の中なら今のとおり DEBUG のログだけ(決定 17)。
- 題と app_id の上限は、窓 1000、群 256、どの題も上限の長さの丸ごとの World が 1 MiB の枠に収まるため(窓 1 つ約 0.9 KiB。推論。V1 の L2 で確かめる)。
  - 注(2026-10-10、M4 の波 1 の統合。開いた項。J-757): V1 の L2(`crates/koke-policy/tests/wire.rs` の `the_largest_world_fits_a_frame`)は、窓 1000 の題と app_id を上限の長さ、群 256 の名を上限にして約 0.98 MB で収まった。ただし札は 8 バイト、home はない。札を `MAX_TAG`(256 バイト)にすると約 250 KB 増え、home でさらに増えるので、丸ごとの World は 1 MiB を越え、kokeWM は encode できない。札を World で切るか上限を下げるか、ここに限りを書くかを、V8 の凍結の候補の前に決める。
- **丸ごとの World の限り**(2026-10-14、V8 で決めた。J-757 を閉じる。J-1062): 札(`MAX_TAG` 256 バイト)と題と app_id の上限は変えず、World を切らず、ここに限りを書く。どの欄も上限の長さで、どの窓も home を持つ World は、窓 700 で 1 MiB の枠に収まり、1000 では収まらない(約 740 まで。推論。`crates/koke-policy/tests/wire.rs` の `a_world_of_the_longest_tags_fits_a_frame_up_to_700_windows`)。収まらない World を kokeWM は送れず、ホストを切り(WARN)、FloatingPolicy が決める(ホストの起動し直しも同じ World で切れ、Supervisor の GiveUp に届く)。札と題を短くするのは段 1(凍結済み)の意味を変え、World の札を切ればホストが札から取り戻す状態(J-159)を黙って失うため、限りを書くほうを採った。

### S7. 状態の表と規則の表

#### 7.1 群の見え方と例外の表(m4-plan 3 の 27、4.6。L0 の表の試験にする)

- **見え方の述語**: 窓が見えるのは、最小化でない、かつ `hidden_by_policy` でない、かつ次のどれか: (a) 群がない、(b) 窓の出力の今の群(`OutputInfo.active_group`)と同じ、(c) 群の出力(`GroupDecl.output`)がどの出力とも合わない(迷子の群)、(d) ドラッグの最中。
- **例外の表**:

| きっかけ | 窓の群 | 見え方 | ポリシーへの知らせ |
|---|---|---|---|
| `SetGroup`、`ManageReply.group` | 命令どおり | 述語どおり | `WindowChanged`(`info.group`) |
| `ManageReply` に群がない(FloatingPolicy を含む) | 窓の出力の今の群(その出力に群が宣言されているとき)、なければ群なし | 述語どおり | `WindowChanged` |
| 対話の移動で別の出力に落とした | 落とした出力の今の群(WF と同じ) | 見える | `WindowChanged`(reason INTERACTIVE、`info.group` が新しい群。ポリシーは `SetGroup` で戻せる) |
| ドラッグの最中 | 変えない | 群に依らず見える(出力の導き方の 1.5 倍のヒステリシスで途中で消えないため) | — |
| rehome(出力が消えた) | 変えない | 群の出力がなければ迷子として見える。出力が戻れば述語どおり | `WindowChanged`(reason REHOMED、`info.output`) |
| rehome の後(追記 2026-11-18、M7 の普段使いの直し 2(家)。出典 U の U1、U2、Q2。Q2 の規則は出典 A) | 変えない(home のある窓は抜けた画面の群のまま) | 抜けている間は迷子として見える(`ShowGroupOf` はそれで出力を切り替えない)。戻ればポリシーが home へ戻し、群は述語どおり | home は、窓が home の画面の上か置く前と別の出力の上に置かれた時と、閉じた時だけ消える(前は `Place` のたび)。`WindowInfo.home.rect` は、home の画面がつながっていればその画面の今の frame の上の戻り先(窓の今の mode で)、なければ覚えた矩形 |
| 群が宣言から消えた(束の後の組で。7.5) | 窓の出力の今の群 | 述語どおり | `WindowChanged` |
| 出力の今の群が宣言から消えた | その出力の群のうちセルの順(行の順、同じ行は列の順。案)で最初のもの。なければ群なし | 述語どおり | `OutputsChanged`(`OutputInfo.active_group`) |
| 段 1 のホストがつながった | 群で隠れた窓を `hidden_by_policy` に移し、群を空にする | 隠れたまま | 段 1 の World のとおり(窓の札は段 2 の `Workspaces` が付けていたもの。J-159) |
| `ResetDeclarations`、GiveUp、手での退避 | 変えない(群は Reset で残す。決定 15) | 述語どおり | — |
| 許した activation が、群に隠れた窓に当たり、その群が窓の出力に見せられない(接続中の別のモニタの群。追記 2026-11-16、M7 の普段使いの直し 1 の HOTPLUG。J-798 の改め、J-8044) | 窓の出力の今の群(出力の今の群は変えない) | 見える | `WindowChanged`(reason CLIENT、`info.group` が新しい群。ポリシーは `SetGroup` で戻せる) |

- kokeWM が命令なしに群を変えるのは、この表の「対話の移動の落とし」と「群か今の群が宣言から消えた」と「段 1 のホスト」だけ(決定 10)。
  - 注(2026-11-16、M7 の普段使いの直し 1 の HOTPLUG。ユーザーの M6 の Note 1): 表の最後の行(許した activation が他のモニタの群の窓に当たる)も、命令なしに窓の群を変える。画面を抜いて挿し直した後、抜いた画面から移って別の画面で動かした窓と、その画面の窓を交互に選ぶと、kokeWM 自身の `ShowGroupOf` が出力に他のモニタの群を見せ(ポリシーの `ActivateGroup` なら `GroupNotForOutput` で断る組み合わせ)、デスクトップの切り替えのように表示が入れ替わっていた。kokeWM の切り替えもポリシーの `ActivateGroup` と同じ規則(`koke_policy::groups::is_for`。迷子の群は見せてよい)を守る(`wm::groups::Groups::may_show`)。wire と行の意味は変えない(段 3、段 4 の凍結のまま)。
- FloatingPolicy は群を知る(m4-plan 3 の 28): 群が宣言されていれば、群の切り替え(Ctrl+Super+矢印。群のセルから)を組み込みの動作として持ち、Alt+Tab と許した activation で今の群でない窓に当たるときは、先にその群を今の群にしてからフォーカスする。

#### 7.2 `Request::ActivateGroup` の状態の表(12 の 11。J-157。PR-17)

`Request::ActivateGroup { output, group, cause }`(`ActivateGroupRequest`)。答えは `Reply.activate_group { allow, transition? }` と `Answer.along`。期限は `Activate` と同じ 100 ms。

| 状態 | きっかけ | 振る舞い |
|---|---|---|
| 求めた | ポリシーが期限の内に `allow = true` | `along` を先に当て(群を宣言してから切り替える束が通る)、その後の世界で照らし、群と出力が残っていれば切り替える。遷移は答えの `transition`、なければ遷移の規則の表(7.3)。`along` が対象の群か出力を消したら切り替えず `AnswerDropped` |
| 求めた | `allow = false` | 切り替えない(`along` は当てる)。概観のモードは元の群に戻って終わる(ADR-027 決定 9) |
| 求めた | 100 ms の時間切れ | FloatingPolicy が代わりに答える(許す。`Activate` と同じ)。後で来た答えは `AnswerDropped`(`along` も捨てる) |
| 求めた | 種類の違う答え | 答えのないものとし、代わりの答え(許す)をその場で当てる(B9-02 のまま)。`along` は捨て `AnswerDropped` |
| 求めた | 答えの前に群か出力が消えた | 求めを捨て、来た答えは `AnswerDropped`(`along` も捨てる) |
| 求めた | 同じ出力の次の求め | 新しい求めが勝ち、古い答えは `AnswerDropped` |
| 求めた | 束の後(か出力の変化の後)に、群がその出力のものでなくなった、か出力が消えた | 求めを忘れる。後の束で同じ ID の群をまた宣言しても、来た答えは `AnswerDropped`(`along` も捨てる。追記 2026-10-14、V8。CP-M4-2 の K4-4。J-1069) |
| 求めた | 手での退避 | FloatingPolicy がその場で許す。退避の間の答えは捨て、`AnswerDropped` は送らない(決定 20) |
| — | lock の間 | 求めない(概観のモードは lock で終わる)。ext-workspace の activate(M6)は lock の解除まで待つ |
| — | FloatingPolicy の間(ホストがいない、GiveUp、手での退避) | FloatingPolicy がその場で許す(聞かない) |
| — | 段 1 の接続 | 出さない(群がない) |

#### 7.3 遷移の規則の表(12 の 6、12 の 10。J-152、J-156。PR-17)

上から先に見る。`EFFECT_UNSPECIFIED`(と、指定のない `AnimationSpec`)は「指定なし」で次の列へ進み、明示の `EFFECT_NONE` は即時で止まる。3 の列は config.toml の `[animations]`(既定の値は WF と同じ。ADR-027 決定 10)。

| きっかけ | 1. 命令の遷移 | 2. 規則の表(`SetAnimationRules`) | 3. config.toml の `[animations]` |
|---|---|---|---|
| 開く | `ManageReply.open` | — | `open`(zoom 400 ms circle) |
| 閉じる | — | trigger CLOSE | `close`(zap 250 ms linear) |
| 最小化(ポリシー) | `SetMinimized.transition` | — | `minimize`(squeezimize 500 ms sigmoid) |
| 最小化(クライアント) | — | trigger MINIMIZE | `minimize` |
| 大きさの状態(ポリシー) | `SetState.transition`、`Place.transition` | — | なし(即時) |
| 大きさの状態(クライアントの最大化と fullscreen) | — | trigger STATE | なし(即時) |
| 群の切り替え(ポリシーの命令) | `ActivateGroup.transition` | — | `group`(slide 300 ms circle、隙間 20) |
| 群の切り替え(kokeWM の求めの答え) | `ActivateGroupReply.transition` | — | `group` |
| スナップの結果 | `SnapZone.transition` | — | なし(即時) |
| layer の surface の map と unmap | —(契約にない) | — | `layer_fade`(overlay だけ、fade 250 ms circle) |

- 規則の表は前から見て最初に合った規則(`trigger` と `WindowMatch`)を使い、合わなければ 3 の列へ進む(決定 9 の「合わなければ動かさない」を改める)。
- 大きさの変わる遷移は、トランザクションが放したときに始める(`wm::txn` の commit か 100 ms の時間切れ。ADR-027 決定 6)。
- FloatingPolicy、GiveUp、Reset の直後、ホストの起動し直しの間は 1 と 2 の列がないので、3 の列(config.toml の既定)で動く。
- 注(2026-11-24、judgment-log 129 章): kokeWM のデコレーションの最大化ボタンも「大きさの状態(クライアントの最大化と fullscreen)」の行(trigger STATE)で選び、全画面に入る変化も選んだ crossfade で動く(末尾の追記「M8 の普段使い」)。表の列と契約は変えない。

#### 7.4 効果とパラメータの照合

- oneof のパラメータは効果と合うものだけを受ける: `ZoomParams` は ZOOM、`SlideParams` は SLIDE、`SqueezimizeParams` は SQUEEZIMIZE。FADE、ZAP、CROSSFADE、NONE はパラメータを持たない。
- 合わないパラメータ、6 章の上限で断る値(非有限、`Lut` の数、`Spring` の正でない値)は、その遷移の項目を断り(決定 17)、遷移は「指定なし」として次の列へ進む。宣言の中なら `DeclarationsRefused`(`kind` と規則か区域の添字と理由)で知らせる。
- **きっかけごとに受ける効果**(案。計画は効果とパラメータの照合だけを決め、効果ときっかけの組を決めていない。judgment-log J-658): 下の表にない組(開くの SLIDE、群の切り替えの ZAP など)も、合わないパラメータと同じく、その遷移の項目を断り、指定なしとして次の列へ進む。`EFFECT_NONE` はどのきっかけでも受ける(即時)。

  | きっかけ | 受ける効果(NONE のほか) |
  |---|---|
  | 開く | FADE、ZOOM |
  | 閉じる | FADE、ZOOM、ZAP |
  | 最小化(ポリシー、クライアント) | FADE、ZOOM、SQUEEZIMIZE |
  | 大きさの状態、配置、スナップの結果 | CROSSFADE |
  | 群の切り替え | SLIDE |

  凍結の後に組を足すのは、wire を変えないので段を上げずにできる(kokeWM の振る舞いの変更として ADR-022 の追記にする)。

#### 7.5 束の当て(m4-plan 3 の 26。決定 15、17。PR-15)

1 つの `Commands`(と `Answer.along` を先に当てる答え)は、検査と当てを分け、束の後の状態で 1 回だけ当てる。

1. 束の命令を順に `check::command(cmd, &Staged { world, declared })` で照らし(同じ束の前の宣言を足した組で。`DeclareGroups` の後の `SetGroup` と `ActivateGroup` が通る)、通ったものを積む。
2. 積んだ宣言から最後の組を作る。
3. 群の移り(消えた群の窓の行き先、消えた今の群の代わり。7.1 の表)を最後の組に照らして 1 回だけ計算する。途中の宣言(`ResetDeclarations → DeclareGroups(空) → DeclareGroups(前)`)の窓の移りは作らない(窓は動かない)。消えた群の窓の行き先は、束の `Place` を当てた後の窓の出力の今の群(照らした後の矩形でいちばん重なる出力。同じなら後の出力。`Place` が束のどこにあっても同じ。追記 2026-10-11、CP-M4-1 の H3-2。J-915)。
4. 入力とフレームを挟まずに当てる。断った項目は決定 17 のとおりその項目だけで、その組の場所は束の中の前の状態のまま(束に Reset があれば Reset の既定、なければ前の宣言)。

- FloatingPolicy、`bridge::effect`、`&World` に照らす試験も同じ形に合わせる。

#### 7.6 宣言の組の寿命(決定 15 の M4 の実装)

- 持ち主は `app::policy::declarations`(1 つ): バインド(今の `PolicyBindings` を中に入れる)、閉じる規則と最小化と状態の規則(`SetAnimationRules`)、スナップの区域、宣言した群。操作は `reset()`、`stash()` / `restore()`、Supervisor の GiveUp のフック(H4 の上)。
- 場面ごとの組は決定 15 の表のとおり。手での退避の間は、ホストの宣言を当てずに貯め(今の `Failover` は全部捨てる)、戻したときにそのまま当て直す。ホットリロードと続く Reset を挟んでも順を保つ。
- ホストは最初の接続と世代の差し替えのたびに、`ResetDeclarations` と全部の宣言を 1 つの `Commands` で送る(段 2 では段 1 の空の `SetBindings` の強制を置き換える。`CS/Koke.Policy.Host/GenerationalPolicy.cs:227-237`)。SDK は `DeclareGroups` を空でも必ず束に入れ、群の ID はセルとモニタの指紋から決まった値にし、札でなく `World.groups` から取り戻す。段 2 の `Workspaces` は群と一緒に段 1 の札(`ws=C,R`)も付け、群のない世界(段 1 の後)では札から群を作り直す(J-159)。
- 段 1 の接続を選んだら、Welcome の時にバインドのほかの組(規則、区域)を組み込みの既定にし、群は 7.1 の表の「段 1 のホストがつながった」のとおり。
- ADR-018 決定 11(手での退避の間の stand-in)は決定 15 が改めた。ADR-018 にも注す(m4-plan 10 章)。

#### 7.7 答えと一緒の命令(決定 20。J-158)

- 段 2 のホストは、答えと一緒に決めた命令を `Answer.along` に入れ、別の `Commands` にしない。kokeWM は答えを当てるときに `along` を先に同じ束で当て(7.5)、答えを捨てるときは `along` も捨てる。
- 捨てるのは: 期限を過ぎた答え、種類の違う答え(代わりの答えをその場で当てる)、手での退避の間の答え、kokeWM の門で止まった activation(門の検査は `along` より先)。捨てた答えは `AnswerDropped { seq }` で知らせる(手での退避の間は知らせない)。
- lock の解除か map を待つ activation は、`along` も一緒に待つ(`Waiting::Allowed { along }`)。待つ間に対象の窓が消えたら `along` も捨て、`AnswerDropped`。解除のときは今の世界で `along` を照らし、activation と 1 つの束で当てる(待つ間に届いた別の命令の後に当たる)。
- **解除のときの照らしで一部だけが落ちたら、落ちたものだけを捨て、残りを activation と 1 つの束で当てる**(J-158 の (a)。決定 17 の「越えた項目を 1 つずつ断る」と同じ規則)。
- どの要求の答えにも同じ規則(`Manage`、`Binding`、`Activate`、`ActivateGroup`、段 3 の `Request::Toplevel`)。段 1 の接続は今の意味のまま(別の `Commands` はホスト自身の命令)。
- 赤の試験(m4-plan V6): `commands_along_a_late_answer_are_dropped`、`commands_along_an_answer_of_another_kind_are_dropped`、`commands_along_an_activation_typing_holds_off_are_dropped`、`commands_along_a_locked_activation_wait_for_the_unlock`、`commands_along_a_waiting_activation_are_dropped_with_its_window`、`commands_along_a_waiting_activation_apply_after_commands_sent_meanwhile`。段 1 の `commands_sent_ahead_of_a_late_answer_still_apply` は緑のまま。

### S10. ADR-022 の決定の確定と改め(M4 の完了で)

1. **決定 8 を改める**(J-152): 「`ManageReply.open` がなければ動かさない」「`transition` がなければすぐ」を、「なければ指定なしで、遷移の規則の表(7.3)の次の列(規則の表、config.toml の `[animations]`)へ進む。明示の `EFFECT_NONE` は即時」に。列挙の 0 は `EFFECT_UNSPECIFIED`(NONE は 1)。効果の列挙を NONE、FADE、ZOOM、ZAP、SQUEEZIMIZE、SLIDE、CROSSFADE で凍結し、効果ごとの任意のパラメータを `AnimationSpec.params` に足す。
2. **決定 9 を改める**(J-156): きっかけに MINIMIZE(クライアントの最小化)と STATE(クライアントの最大化と fullscreen)を足す。「合わなければ動かさない」を「合わなければ config.toml の既定へ」に。
3. **決定 10 に足す**(J-157): kokeWM から始める群の切り替えは要求 `Request::ActivateGroup`(7.2 の状態の表)で、群を変えるのはポリシーの命令だけ、を保つ。例外の表(7.1)で「kokeWM が自分で窓の出力を変えるとき」の案を確定する。段 1 のホストがつながったときの案(群で隠れた窓を `hidden_by_policy` へ)を確定し、段 2 の `Workspaces` が札も付けることを足す(J-159)。
4. **決定 11 に足す**(J-155、J-156): `SnapTrigger.inner_edges`(DefaultPolicy は左右の縁と角で立てる)、`SnapZone.transition`、`WindowChanged.snap_zone` を採る。
5. **決定 7 に足す**: `Activate.source`(CLIENT、OVERVIEW、SWITCHER)。CLIENT でない `Activate` は `token` を持たない(段 2)。
6. **決定 15 に足す**: 束の当て(7.5。検査と当ての分け、群の移りは束の後に 1 回。PR-15)と、宣言の組の持ち主(7.6)。
7. **決定 17**: `DeclarationsRefused` を採る。断った遷移は指定なしとして次の列へ(6 章)。
8. **決定 20 を確定する**: `Answer.along` と `AnswerDropped` を採り、開いた問い(解除のときの一部の落ち)を J-158 の (a) で閉じる(7.7)。
9. 決定 5–7 の WorldDelta とポインタは、スケッチの 4.1 のとおり確定する。題と app_id の上限(6 章)は段によらない。
- 追記(2026-10-14、V8): 1–9 は凍結の候補で実装と照らした(S11–S13)。確定は M4 の完了(最後の凍結は再関門 R の後)。

### S11. 互換の行列

ホストと kokeWM の組ごとに、どの段で話すか。kokeWM は M3(Z7b)から版の範囲を受け、M4 は [1, 2]。

| ホスト(Hello) \ kokeWM | M3-0(`main`、Z7b の前。版の完全一致) | M3([1, 1]) | M4([1, 2]) |
|---|---|---|---|
| M2、M3-0(`protocol_version` 1、`min_version` なし) | 1 | 1 | 1 |
| M3(1、1) | 1 | 1 | 1 |
| M4(2、1) | 断る(Hello の版が 1 でない。ホストは終了コード 1) | 1 | 2 |
| 段 2 だけ(2、2) | 断る | 断る(`SessionError::Version`) | 2 |

- M3-0 の kokeWM が M4 のホストを断るのは、Z7b(版の範囲)の前の形のため。`main` は M4 の前に M3 を受け、パッケージを出すのは M4 の後(m3-plan 11 章)なので、この組は配られない(J-1058)。
- 試験:
  - 表そのもの(M3 と M4 の kokeWM の列): `crates/koke-policy/tests/compatibility.rs` の `every_host_and_kokewm_of_m2_to_m4_talk_at_the_highest_stage_they_share`(`Arbiter` に各 Hello)。
  - (i) 段 1 のホスト × M4: e2e `nested_stages::nested_stage1_host`(煙。C# の既定のホストを `KOKE_POLICY_HIGHEST_VERSION=1` で段 1 に限り、配置と workspace の切り替えが M3 のとおり、kokeWM は後の段の命令を何も断らない)。L2 `app::policy::tests::tier2` の段 1 のホストの試験(群で隠れた窓を `hidden_by_policy` へ、群を宣言できない、段 2 の答えの部分を外す)。
  - (ii) M4 のホスト × 段 1 の kokeWM: 適合の試験(`check-cs.sh` の 5。偽の kokeWM が `Welcome` 1 で迎え、本物の C# のホストが段 1 の筋書きを全部通す)と C# の `AWelcomeWithAnyVersionTheHostSpeaksStartsThePolicyAtIt`。M3 のビルドの kokeWM を使う e2e(m4-plan の `nested_tier2_host_on_tier1_compositor`)は書いていない(固定した M3 のビルドか、kokeWM を [1, 1] に限る口が要る。J-1059)。
  - (iii) 段 2 → 1 → 2 の差し替え: L2 `hosts_of_stages_2_then_1_then_2_lose_no_hidden_window` と e2e `nested_stages::nested_tier_switch_keeps_hidden_windows`(ホストを pid で殺し、Supervisor が次の段で起こす。隠れた窓はどの段でも隠れたまま、各段のキーで見つかる)。
- **ホストの版の上限**(J-1060): C# のホストは環境変数 `KOKE_POLICY_HIGHEST_VERSION`(1 か 2)で申し出る版の上限を下げる。段 2 で困った kokeWM の下で段 1 に戻す逃げ道と、上の e2e の段 1 のホスト。空か未設定は全部の版、話さない版や数でない値は起動の誤り(終了コード 1、標準エラーに 1 行)。`HostSetup.HighestVersion`。

### S12. 凍った記述子と互換の試験

- `proto/kokewm/policy/v1/frozen/`: `tier1.binpb`(段 1。`PROTO` の 3686268、30216d1 まで同じ)と `tier2.binpb`(段 2 の凍結の候補。0b1b046)。作り方は同じディレクトリの `README.md`。作り直さない(段 2 は最後の凍結までにその面を変えたときだけ。J-1055)。
- `crates/koke-policy/tests/compatibility.rs`: 凍った段の全部のメッセージ、フィールド(番号、名前、型、型名、ラベル、oneof の所属、proto3 の optional)、列挙の値が今のスキーマに同じ形であること(足したものは通る。option と json_name は比べない: `World.pointer` の `deprecated` は段 2 で足した。J-1056)、段 2 の記録が段 1 の記録を全部持つこと、写しのスキーマでフィールドを消す、番号を付け替える、型を変える、名前を変える、oneof に入れる、列挙の値を消す、付け替える変更で落ち、足し算で通ること。凍った段のメッセージの `reserved` の範囲は、その番号が今も reserved か、新しいフィールドが取ったときだけ縮んでよい(範囲を消す、番号を空けたまま縮める変更で落ち、100–101 にフィールドを足して縮める変更で通る。決定 1 の注。CP-M4-4 の R5-5、2026-10-15 の POL。`a_reserved_range_shrinks_only_for_new_fields`)。今のスキーマの記述子は試験の中で `protoc`(prost-build の見つけ方)で作る。記述子は prost-types で読む(koke-policy の dev-dependency。J-1057)。
- `World.pointer`: `PROTO` で `[deprecated = true]`、prost の生成物で `#[deprecated]`(`the_worlds_pointer_is_deprecated`)、C# の生成物で `Obsolete`(xunit `TheWorldsPointerIsObsolete`)。`-D warnings` と `TreatWarningsAsErrors` の下で、段 1 の写しの 3 か所(波 1 の追記の 1)だけが名指す。

### S13. 凍結の候補で開いたままのもの

- e2e `nested_tier2_host_on_tier1_compositor`(S11 の (ii)。J-1059)と `nested_policy_reset_bundle`(ホットリロードの Reset と宣言の束。今は `nested_policy_hot_reload` と L2 の束の試験が見る)、段 2 の適合のベクトル(J-814 が V8 に回したもの): 書いていない。CP-M4-4 の前に、要るかを決める(J-1061)。
- 追記(2026-10-14、M4 の波 5 の作業者 E2E。judgment-log 24 章): 3 つとも書いた。
  - (ii) の e2e `nested_stages::nested_tier2_host_on_tier1_compositor`(全部の段の `#[ignore]`): M4 の C# の既定のホスト(段 1 と 2)を、M3 の kokewm(30216d1。`frozen/tier1.binpb` の木)が段 1 で迎え、配置と workspace の切り替えが M3 のとおり、M3 の kokewm のポリシーの WARN が 1 行もない(何も断らず、切らない)。M3 の kokewm は `scripts/tier1-subject.sh` が `git archive` で `target/e2e-tier1-src` に出して `target/e2e-tier1-subject` にビルドし、`check-gpu.sh --tier full` が e2e の前に回して `KOKEWM_E2E_TIER1_BIN` で渡す(J-1280–J-1282。S11 の (ii) の「書いていない」を閉じる)。
  - e2e `nested_policy::nested_policy_reset_bundle`: ランチャのホストのソースの既定のポリシー(段 2)を、窓が 2 つの群にある間に編集して保存する(workspace の鍵を Alt+Super に)。新しい世代が同じ接続で(hello は増えない)宣言し直し(同じ数、断り 0)、群は Reset で残り(隠れた窓は隠れたまま)、古い鍵は結ばれず(フォーカスのクライアントに届く)、新しい鍵が切り替える。決定 15 の「kokeWM は接続と Reset の回数をログにだけ数える」の行は実装にない(J-1293)。
- 追記(2026-10-15、M4 の polish の作業者 POL。judgment-log 27.3): 決定 15 の数のログを入れた(J-1293 を閉じた)。kokeWM はホストを迎えるたびに INFO の 1 行 `a policy host was welcomed`(`version`、`connections`、`resets`)を、`ResetDeclarations` を断らずに当てた束ごとに INFO の 1 行 `the policy host reset its declarations`(`connections`、`resets`)を書く。数は kokeWM の起動からで、ホストにもポリシーの世界にも出さない。L2 `the_connections_and_the_resets_are_counted_in_the_log`。S12 に `reserved` の検査を足した(CP-M4-4 の R5-5)。段 2→1→2 の L2 と e2e は、ホストの間(FloatingPolicy の番)にも隠れた窓が見えないことを見る(L2 はホストを落とした直後の見え方、L2 と e2e はクライアントの surface の出力の enter と leave の数が差し替えの前後で変わらないこと。CP-M4-4 の R5-6)。その e2e が、段 1 のホストを迎える束の中で群の隠していた窓が一度出力に入って出ることを見つけたので、迎えの `SetHidden` を群の移しより先に当てるように直した(J-1426)。
  - 段 2 の適合のベクトル `proto/kokewm/policy/v1/conformance/stage2-groups.json`、`stage2-grid.json`、`stage2-world-changes.json`(頂の `"stage": 2`。段 2 の世界にはポインタがなく、要求が持つ)。koke-policy の適合の試験は段 2 で迎え、kokeWM のように `tier::outgoing` の形で送り、世界の変化は `WorldDelta`(空は送らない)、命令の束は `bundle::check`(段 1 の見本も同じ照らし)、答えの `along` も照らす。段 2 のホストの最初の束は `ResetDeclarations` で始まり、宣言を全部持つ(決定 15)。FloatingPolicy は既定のホストの群と grid の鍵の押し(`ifBound`)を飛ばし、既定のホストは飛ばさない。C# の xunit も同じベクトルを段で迎えて回す(世界は丸ごと。J-1283–J-1286)。

## 追記: M6 の波 1a の K1(2026-10-23、段 3 の型と純粋な関数)

m6-plan 5 章の K1。正は `docs/design/m6-stage3-freeze.md` の表(A3 と CP-M6-0 で確定)と m6-plan 4.3、4.3a、4.11 で、決めたところは judgment-log 66.1(J-3568–J-3592)。app の結線は K2、C# の段 3 の型は K3、凍結の候補は K5。

1. **番号**: `PROTO` に凍結の表 1.1–1.5 の段 3 の入口(`Request.toplevel = 6`、`FromPolicy.declare_image = 6`、`Event.images_evicted = 13`、`Event.ui = 100`、`Event.ui_state = 101`、`Command.ui_declare = 100`、`Command.ui_patch = 101`。`Event` と `Command` の予約は 102–199 に縮めた)と 4.3 のメッセージを入れ、番号、名、oneof、optional、reserved を `protoc` 36.1 の記述子で表と照らした(全部合った)。prost と C# の生成物を作り直した。`DeclareCursor`(`Command` の 19、`DeclarationKind` の 4)は入れず、予約もしていない(おまけの判定 CP-M6-3 まで。J-3568)。
2. **断りの理由**: `RefusedDeclaration.reason` は `optional DeclarationRefusal`(INVALID、BUDGET、UNKNOWN_IMAGE、STALE)で、ないことは段 2 の断り(J-3569)。段 3 の接続では段 2 の宣言の断りに INVALID を付け、段 2 の接続には `tier::outgoing` が段 3 の部分を外して送る(J-3570)。
3. **照らし**: 1 つの UI の宣言の検査(`ui::check`)、差分の全部か無しの当て(`ui::patch`)、束の後の組の検査(`ui::UiDeclarations::apply`。順、revision、STALE、予算)。束を越えた予算は束の UI の命令を全部 `BUDGET` で断り、束の Reset は残す(J-3573、J-3592)。
4. **版の範囲**: `PROTOCOL_VERSIONS` は [1, 2] のまま(J-3571)。段 1 を外して [2, 3] にするのは K2 と K5。kokewm-core は段 3 の命令を宣言として受けて何もしない腕だけを持つ。
5. **wire の見本**: `testdata/tier3/` の 23 のファイルは Python の protobuf の `json_format` で作った(段 2 の見本を全部バイトで作り直せた道具。git の外)。正になるのは K3 の C# の `Tier3FixtureTests` がバイトで作り直してから(J-3586)。

## 追記: M6 の波 1b の K3(2026-10-23、C# の段 3 の型)

m6-plan 5 章の K3。決めたところは judgment-log 68.4(J-3735–J-3750)。

1. **SDK の API 3**(決定 16 の続き): `KokeSdkApi(3)`。段 3 の型は SDK 自前のもので(`SdkApiTests` が Wire と Google.Protobuf の型を出さないことを見る)、名は `PROTO` と同じ `Ui` の接頭。列挙は契約の値で UNSPECIFIED を持たず、ないことは null(J-3737)。前の版の record の公開の構築子は変えず(足したのは init のプロパティ)、`SdkApiTests` が版ごとの写しで見る(J-3745)。
2. **toplevel の口**: `IPolicy.DecideToplevel` は既定の実装で許す。API 2 のポリシー(知らない要求で投げる `Decide`)も変えずにコンパイルでき、タスクバーを許す。既定のポリシーは許した `activate` に群の切り替えを `along` で付ける(凍結の表 3 章。J-3741)。 注(2026-12-06。judgment-log 148.2 の J-12275): 許した、最小化した窓の戻し(`SetMinimized(false)`)にも付ける。kokeWM がそれを activate として仕上げるので(T3 の行 1 の注)。
3. **送り分け**: ホストは [1, 3] を話す(段 1 を外すのは K5。J-3742)。段 2 の接続には UI の命令と `DeclareImage` を送らず、種類ごとに 1 回 WARN(凍結の表 2 章)。知らない `UiEventKind` の事象は丸ごと捨てる(J-3740)。
4. **wire の見本**: C# の `Tier3FixtureTests` が 20 の `.frames` を JSON からバイトで作り直した(`ui-non-finite` の NaN の符号だけが違い、C# の書いたものにした)。見本 3 の木は SDK の型で書いてもバイトで同じ(J-3743)。上の 5 の「正になる」条件はこれで満ちた。


## 追記: M6 の k = 2(2026-10-29、M6 の波 4a の K5)

決定 4 の表の M6 の下限 k(J-273 の (a))を実装した。決めたところは judgment-log 81.4(J-4611–J-4613)。

1. **範囲**: kokeWM は [2, 3](`KP/session.rs` の `PROTOCOL_VERSIONS`)、内蔵のホストは [2, 3](`PolicySession.MinProtocolVersion = 2`、`KOKE_POLICY_HIGHEST_VERSION` は 2 か 3)。段 1 だけのホスト(M2 の `min_version` のない Hello と M3 の [1, 1])は Hello で切る(`SessionError::Version`、WARN `cutting the policy host … a policy speaks protocol versions 1, kokeWM 2 to 3`)。ホストがいないときと同じく FloatingPolicy が決め、Supervisor の起こし直しも同じ答えで GiveUp に届く。ホストの側の「1 つ前の段を受ける」は [2, 3] で、M5b の kokeWM([1, 2])の下では段 2 で話す。
2. **外したもの**: `tier::outgoing` の段 1 の変換(段 1 の世界、要求、事象の形)、app の段 1 のホストを迎える道(群を `hidden_by_policy` に変える。m4-stage2-freeze 7.1 の行)、それに依る L2 と e2e(段 1 のホストを断る試験に置き換えた)。適合のベクトルの段 1 の 14 本は段 2 で回す形に書き直した(J-4613)。
3. **残したもの**(J-4612): スキーマの `World.pointer`(deprecated のまま。決定 5)、契約の型の `World.pointer` と prost の変換の `#[allow(deprecated)]`、C# の `WireMapping` と `Warmup` の段 1 の世界のポインタの読み。kokeWM の [2, 3] は世界のポインタを送らないので、どれも働かない。`Command::version` の 1(命令が入った段)と、C# の `TierGate` と `GenerationalPolicy` の版の数で分ける道も残る(xunit は明示の [1, 3] の範囲でその道を見る)。
4. **互換の行列**: 下の追記の T6。

## 追記: M6 の段 3(凍結の候補。2026-10-29、M6 の波 4a の K5)

m6-plan 5 章の K5 で、段 3(決定 12–14、決定 17 の段 3 の分)を凍結の候補にした。`docs/design/m6-stage3-freeze.md` の 1–3 章と 6 章(A3 と CP-M6-0 で確定し、K1–K4R、U5、K6 の注を持つ)を同じ番号(T1–T3、T6)でここに写した(その文書の見出しは指し示しとして残る。コードの注の「m6-stage3-freeze 2」などはそこからここへ来る。M4 の J-1054 と同じ形)。4 章(wire の見本)と 5 章(凍結と互換の試験)はその文書に残る。決めたところは judgment-log 81.4(J-4609–J-4626)。最後の凍結は再関門 R の後(m6-plan 7.5)。凍結の候補の後に段 3 の面に足すものが見つかったら、足す前にユーザーに聞く(m6-plan 2.3)。

注(2026-11-07、K5 の最後の凍結。judgment-log 92.8): **段 3 を最後の凍結にした**(再関門 R、CP-M6-R の直しと監査の後)。凍結の候補の後に段 3 の面は変わっていない(T7 の注)ので、凍った記述子は候補のまま。これから段 3 の面に足すものは段 4 で(ADR-032)。この追記の T0–T9 は段 3 の最後の形として残り、決定 12–14 と決定 17 の段 3 の分の確定は M6 の完了(T8)。

### T0. この候補で決めたこと

1. **デコレーションカーソルを段 3 に入れた**(おまけを作る判定、J-4532。決定 14): `Command.declare_cursor = 19`、`DeclarationKind` の 4 `CURSOR`、`CursorId`、`CursorLook`(`image` 1 は `DeclareImage` の鍵、`tree` 2 は `UiNode`: スケッチの `UiTree` は作らなかったので根のノード)、`UiNodeRef`(`slot` は `UiSlotId`)、`CursorScope`(`everywhere`、`windows` は `WindowMatch`、`hover`)、`CursorForm`(`REPLACE`、`DECORATE`)、`DeclareCursor { id, look, hotspot, scope, form, brightness }`。`look` がなければそのカーソルを忘れ、ほかのフィールドは読まない。`look` があれば `hotspot`、`scope`、`form` が要る(J-4609)。kokeWM は束の後の組で検べる(`KP/cursor.rs`。m6-plan 3 の 46: 同じ流れの前の `DeclareImage` を知っている): 64 の id を越える新しい id、32 バイトでない鍵、NaN と無限、ClientArea か役割か縁かガラスを持つ木と 64 を越えるノードの木は `INVALID`、持っていない画像は `UNKNOWN_IMAGE`(その鍵)、明るさは 0–8、hotspot は ±256 にクランプ(J-4610)。範囲の優先(UI のノードの hover > 窓 > 全体)と描き方は app(m6-plan 4.8、C2–C4)。削る判定に変われば、`declare_cursor = 19` を `reserved 19;`、`DeclarationKind` の 4 を `reserved 4;` にして `tier3.binpb` を作り直す(`frozen/README.md`)。
2. **1 MiB を越える宣言の組**(K4R の J-4034 の案): 段 3 では契約を変えない(J-4614)。普通の宣言の組は 1 MiB の枠に遠く、越える呼びは今のまま投げたことにする(J-3915)。分ける形が要れば段 4 で `Commands.continues` を足す。
3. **遅れて捨てられた答えの UI**(J-4080 の残り、J-4089 (4)): kokeWM が捨てた答え(遅れ、別の種類)と一緒に送った UI の命令は、ホストが送った後なので SDK の送りの戻しでは戻らない。ホストは UI の命令を運んだ答えの場所を seq ごとに覚え(最後の 64)、その seq の `AnswerDropped` を受けると、その場所を SDK の今の宣言で丸ごと宣言し直させる(新しい revision。J-4615)。場所の差分が古ければ前からの `STALE` で宣言し直す。注(2026-10-29、波 4a の監査。judgment-log 81.7 の J-4659): 決定 20 の表の 2 つの行では、kokeWM は `along` を当ててから `AnswerDropped` を送る(切り替えの答えの `along` がその群か出力を取り去る: `apply_group_switch`。タスクバーの許しの `along` がその窓を閉じる: `taskbar_allowed`)。その答えが UI を運んでいれば、ホストは kokeWM が当てた場所も新しい revision に宣言し直す。害は、その場所の窓の余分な組み直しと、宣言し直しが着く前に kokeWM が前の revision で送った `UiEvent`(クリック)と `UiStateNotice` が SDK に古いとして捨てられることだけで、受ける。`AnswerDropped` が `along` を当てたかを言う形は契約の次の段の候補(81.4 の J-4629 の (c))。注(2026-10-30、CP-M6-4 の直し H4 の H4-1。judgment-log の J-4840、J-4841): 宣言し直しは `AnswerDropped` を聞いた呼びだけでなく、毎回の呼びの終わり(SDK の `DecorationSet.Flush`)が待っている場所を取ってする。その呼びが投げたか 1 MiB の枠を越えて送られなければ、送りの戻しで場所が戻り、次の呼びが送る。世代の開きは場所を全部丸ごと宣言するので、待っている場所を取る(開きが送られなければ戻る)。契約は変えない。注(2026-10-30、CP-M6-4 の 2 回目と並べた束 FX5 の FX5B。CP-M6-4 の H4-C1。judgment-log の FX5B の節): **ホストは UI の命令を答えに入れない**(H4-C1 の (b))。答えと一緒に決めた UI の命令(`UiDeclare`、`UiPatch`、`DeclareCursor`。`along` と束縛の `Run` の中のもの)は、その答えの前に別の `Commands` で送る(画像と段 1 の前例と同じ。`GenerationalPolicy.Decide` の `TakeUi`)。kokeWM はそれを来たときに当てるので、答えを鍵の間や窓の map まで持っても、後で当てても捨てても、SDK の持つ UI は kokeWM の持つものと同じになる。これで J-4629 の「持った答えの `along` の古い revision の `UiDeclare` が後の束の新しい revision を上書きする」穴(H4-C1)と、上の宣言し直し(`AnsweredUi`、64 の限り、J-4659 の余分な宣言し直し、H4-1 の `Lost` と `TakeDropped`)はなくなった(消した)。`AnswerDropped` は UI について何もさせない。契約の面は変えない: 段 3 のどのホストも答えに UI を入れてよいままで、入れたホストには J-4629 の順の穴が残る。kokeWM の側で古い revision の `UiDeclare` を `STALE` で断る案は面の意味を広げるのでユーザーの決め(handoff.md に勧めを書いた: 今は採らず、SDK の外のホストが現れたら R か次の段で。handoff.md は作者の手元のメモで、このリポジトリには入れない: 2026-12-15 の注)。
4. **段の範囲**: 上の追記「M6 の k = 2」。

### T1. 凍結の表(段 3 で足すもの)

「なければ」は、そのフィールドを送らないときの意味。凍結するのは番号、名前、型、oneof の所属、列挙の値と、この表の意味。「段」は計画 12 の 2 の段(A は削らない、おまけは CP-M6-3 で判定)。

#### T1.1 契約の入口

| 場所 | 番号 | 型 | 意味(なければ) | 段 | 決定、出どころ | 照らし(5c089bc) |
|---|---|---|---|---|---|---|
| `Request.toplevel` | 6 | `ToplevelRequest` | — | A | 決定 13、計画 3 の 10 | 空き。`PROTO:409` に注 `// 6: toplevel (version 3).` |
| `Reply.allow` | 3 | 既存の bool | `Request::Toplevel` の答えにも使う(新しい枝を足さない) | A | 決定 13「`Activate` と同じ形」 | 既存 |
| `FromPolicy.declare_image` | 6 | `DeclareImage` | — | A(U0) | 決定 14、計画 3 の 52 | 空き。注 `// 6: declare_image (version 3).` |
| `Event.images_evicted` | 13 | `ImagesEvicted` | — | A(U0) | 計画 3 の 52、4.10 | `Event.kind` の次の空き(1–12 を使用) |
| `Welcome.ui_limits` | 2 | `UiLimits` | 段 2 以下の接続(UI がない)。段 3 の接続ではいつもある | A | ユーザーの答え J-3648、CP-M6-1 の J-3668、ADR-022 決定 3 の「`Hello` と `Welcome` に新しいフィールドを足す」(K2、2026-10-24) | `Welcome` は 1 だけ |
| `Event.ui` | 100 | `UiEvent` | — | A | 決定 12 | `reserved 100 to 199` を `102 to 199` に縮める(A3: `ui_state` と一緒に) |
| `Event.ui_state` | 101 | `UiStateNotice` | — | A | 計画 3 の 59(2026-10-23。A3 で足した) | 同上 |
| `Command.ui_declare` | 100 | `UiDeclare` | — | A | 決定 12 | `reserved 100 to 199` を `102 to 199` に縮める |
| `Command.ui_patch` | 101 | `UiPatch` | — | A | 決定 12 | 同上 |
| `Command.declare_cursor` | 19 | `DeclareCursor` | — | おまけ。削ったら `reserved 19;` | 決定 14、計画 12 の 21 | 空き(`Command.kind` は 1–18) |
| 注(K5) | | | | 作る(J-4532)。入れた: 段 3 | | `PROTO` の 19 に `DeclareCursor declare_cursor` |
| `RefusedDeclaration.reason` | 4 | `DeclarationRefusal` | 段 2(理由は `detail` の文だけ) | A | 計画 4.11、3 の 52 | `RefusedDeclaration` は 1–3 |
| `RefusedDeclaration.image` | 5 | bytes(32) | 理由が `UNKNOWN_IMAGE` でない | A | 計画 3 の 52 | 新 |
| `RefusedDeclaration.slot` | 6 | `UiSlotId` | UI の宣言でない | A | 新(SDK がどの場所の宣言を直すかを知る) | 新。型は 1.4 の `UiSlotId`(A3) |

- `index` の意味の足し: UI の宣言(`ui_declare`、`ui_patch`)では、その命令の `Commands` の中の位置。`DeclareImage`(FromPolicy の枝で、列がない)では 0。
- 段 3 で足さないもの: `ToPolicy` と `Hello` は変えない(handshake は凍結。決定 3)。`Answer`、`Reply` に新しい枝はない。注(2026-10-24、K2): `Welcome` には段 3 のフィールド `ui_limits = 2` を足した(上の行。決定 3 の足し方。handshake の順、区切り、番号、選び方は変えない)。`UiLimits` の意味: `max_nodes` は 1 つの場所の木(窓の差分の後の木も)のノードの上限で、越える宣言は `INVALID`。段 3 では 4096 以上。後の kokeWM は上げてよく、下げない。ホストは上限を読んで自分の木を縛る(K4)。

#### T1.2 新しいメッセージ(toplevel)

```proto
// Where a taskbar wants a window fullscreen. Version 3.
message FullscreenAction {
  bool fullscreen = 1;
  // Absent: the output the window is on. Not sent when `fullscreen` is false.
  PolicyOutputId output = 2;
}

// What a taskbar (wlr-foreign-toplevel-management) asks of a window. Version 3.
message ToplevelAction {
  oneof kind {
    Empty activate = 1;
    Empty close = 2;
    bool set_minimized = 3;
    bool set_maximized = 4;
    FullscreenAction set_fullscreen = 5;
  }
  // 6: set_rectangle, a hint kokeWM keeps itself (m6-plan 12.6): never a request.
  reserved 6;
}

// Answered as Activate is: `Reply.allow`, after the commands decided along with it.
// 100 ms; FloatingPolicy allows. Version 3.
message ToplevelRequest {
  PolicyWindowId id = 1;
  ToplevelAction action = 2;
}
```

- スケッチ 5.1 からの改め: `set_rectangle = 6` を外して `reserved`(計画 12 の 6、J-393)。`unset_*` は bool の偽、`unset_fullscreen` は `fullscreen = false`。
- `PolicyWindowId` は `wm::export` の `ExportId` → `WindowId` → `PolicyWindowId` の写しで app が作る(決定 13 の 2 つ目。内部の型を契約に出さない)。

#### T1.3 新しいメッセージ(画像)

```proto
// An image the policy's declarations name by its key, sent once per connection before its
// first use (one image a message). kokeWM checks the key and keeps the image across
// generations and the host's restarts. Version 3.
message DeclareImage {
  // SHA-256 of "kokewm-image-v1", width, height and scale120 (each a little-endian u32),
  // then rgba.
  bytes key = 1;
  uint32 width = 2;
  uint32 height = 3;
  // The output scale the pixels are for, in 120ths (120 to 480).
  uint32 scale120 = 4;
  // Premultiplied RGBA8, rows top to bottom, SDR colors (1.0 is the reference white).
  bytes rgba = 5;
}

// kokeWM no longer holds these images: the host sends them again before it uses them.
// Version 3.
message ImagesEvicted {
  repeated bytes keys = 1;
}
```

- スケッチ 5.2 からの改め(計画 3 の 52 の鍵に合わせた。J-3366): `sha256`(rgba だけの hash)を `key`(寸法とスケールを含む hash)に、`double scale` を `uint32 scale120` にした。鍵を決まったバイトで作るため(double のバイトを hash に入れない)と、DP-2 の 1.5 の画像(180)を正確に名指すため。範囲は計画 4.10 の「scale 1–4」を 120–480 に写したもの。kokeWM は鍵を app で検算する(`sha2`。koke-policy の依存は増やさない。決定 14)。

#### T1.4 新しいメッセージ(UI の木)

注(2026-10-23、A3): 波 0 の「計画 4.3 の形のまま。下の 4 つのほかは作業者 2 の表」を、全部の UI のメッセージの番号の表にした。本文の proto は計画 4.3(段 3 の最後の形)で、この表と同じ番号。食い違えばこの表が勝ち、計画を同じコミットで直す。`reserved` は前の案で使った番号で、凍結の記録に入れて使い回さない。

| メッセージ | フィールド(番号) | 注 |
|---|---|---|
| `UiNodeId` | `value` 1(uint32) | SDK の構造の ID。0 はノードを名指さない |
| `UiSlotId` | `value` 1(uint32) | ホストが付ける。スケッチの `UiSlot`(oneof の場所)は作らない(場所の種類は `UiDeclare.kind`) |
| `UiDeclare` | `slot` 1、oneof `kind` { `decoration` 2 }、`reserved 3`(ポリシーの overlay。段 4)、`revision` 4(uint32。CP-M6-0) | kind なしは場所を忘れる。スケッチの `UiTree` は作らない(`UiDecoration.root`)。`revision` はホストが付ける 0 でない値で、場所の宣言ごとに新しい値(0 は `INVALID`)。kokeWM は等しいかだけを見る |
| `UiDecoration` | `match` 1(段 2 の `WindowMatch`)、`insets` 2、`root` 3、`space` 4、`insets_cases` 5、`default_package` 6、`rebuild_on` 7 | `match` は段 2 の型を使い回す(J-3367 を確定。題と app_id の照合は原子の `UiMatcher`) |
| `UiInsets` | `top` 1、`right` 2、`bottom` 3、`left` 4(uint32) | |
| `UiNode` | `id` 1、`role` 2(optional)、`edges` 3(既存の `ResizeEdges`)、`children` 4、`content` 5、`style` 6、`hover` 7、`pressed` 8、`reserved 9, 10`(`inactive`、`transition`。名も予約)、`edge_band` 11(optional)、`motion` 12、`cases` 13、`present` 14、`animation` 15、`animations` 16、`bindings` 17 | `role` は「0 は送らない」の規則で、ない = 役割なしにするため optional |
| `UiContent`(oneof `kind`) | `box` 1、`text` 2、`image_key` 3、`client_area` 4、`icon` 5 | `image_key` は 1.3 の `key`。段 4 の `ShaderFill` の置き場(この oneof か `UiFill` の oneof)は M7 が決める(ADR-032 決定 9 の注)。どちらも oneof の足し算で段 3 を変えない |
| `UiText`(oneof `kind`) | `literal` 1、`window_title` 2、`window_app_id` 3 | |
| `UiStyle` | レイアウト 1–14、`reserved 20, 24`(`background`、`shadow`。名も予約)、`border_width` 21、`border_color` 22、`corner_radius` 23、`opacity` 25、文字 30–35、`offset` 40、`scale` 41、`rotation` 42、`origin` 43、`fill` 44、`backdrop` 45、`shadows` 46、`blend` 47 | 列挙のフィールドは全部 optional |
| `UiEdges`、`UiVec2`、`UiOrigin` | `top` 1 … `left` 4 / `x` 1、`y` 2 | |
| `UiLength`(oneof `kind`) | `auto` 1、`px` 2、`fraction` 3 | |
| `UiFontFamily`(oneof `kind`) | `generic` 1、`name` 2 | |
| `UiFill`(oneof `kind`) | `solid` 1、`gradient` 2、`image` 3 | |
| `UiGradient` | oneof `shape` { `linear_degrees` 1、`radial` 2 }、`stops` 3 | |
| `UiRadial`、`UiStop` | `center` 1、`radius` 2 / `offset` 1、`color` 2 | |
| `UiImageFill` | `image_key` 1、`anchor` 2(optional)、`fit` 3(optional)、`opacity` 4(optional) | |
| `UiBackdrop` | `blur_radius` 1、`saturation` 2(optional)、`tint` 3、`under_client` 4(optional) | |
| `UiShadows`、`UiShadow` | `items` 1 / `color` 1、`radius` 2、`offset_x` 3、`offset_y` 4、`spread` 5、`blend` 6(optional) | 包みは「未指定」と「影なし」を分ける |
| `UiPatch` | `slot` 1、`ops` 2、`window` 3、`revision` 4(uint32)、`rebuild_id` 5(optional uint32。CP-M6-0) | `window` のある差分はその窓の前の差分を丸ごと置き換える。`revision` が場所の今の宣言と違えば、場所の差分は `STALE`、窓の差分は捨てる(DEBUG と数)。`rebuild_id` は窓の差分が答える知らせ(計画 4.3a の「組み直し」) |
| `UiOp`(oneof `kind`) | `replace` 1、`insert` 2、`remove` 3、`set_style` 4、`set_text` 5、`set_insets` 6、`set_motion` 7、`update_node` 8 | |
| `UiInsert`、`UiSetStyle`、`UiSetText`、`UiSetInsets`、`UiSetMotion` | `parent` 1、`index` 2、`node` 3 / `id` 1、`state` 2、`style` 3 / `id` 1、`text` 2 / `insets` 1、`cases` 2 / `id` 1、`motion` 2 | |
| `UiEvent` | `slot` 1、`window` 2(いつもある)、`node` 3、`kind` 4、`button` 5、`revision` 6(CP-M6-0) | スケッチ 5.3 に `button` を足した(1.5)。`revision` は押したときの場所の宣言で、ホストは今の revision でない事象を今の callback に渡さない |
| `UiMotion` | `tracks` 1、`reserved 2`(`origin`。`UiStyle.origin` へ) | |
| `UiTrack`、`UiSegment` | `trigger` 1、`segments` 2、`repeat` 3(optional) / `delay_ms` 1、`duration_ms` 2、`value` 3、`curve` 4(段 2 の `Curve`) | |
| `UiMotionValue`(oneof `kind`) | `offset` 1、`scale` 2、`rotation` 3、`opacity` 4、`tint` 5 | |
| `UiStateSpace`、`UiAtom`(oneof `kind`) | `atoms` 1 / `state` 1、`matcher` 2 | |
| `UiMatcher` | `field` 1、`kind` 2、`pattern` 3 | |
| `UiMask`、`UiCase`、`UiInsetsCase` | `bits` 1 / `when` 1、`style` 2 / `when` 1、`insets` 2 | |
| `UiRebuildInputs`、`UiStateNotice` | `atoms` 1、`title` 2、`app_id` 3 / `slot` 1、`window` 2、`atoms` 3、`revision` 4、`rebuild_id` 5(CP-M6-0) | `rebuild_id` は kokeWM が窓と場所ごとに増やす uint32(wrap してよい。等しいかだけを見る) |
| `UiAnimation`(oneof `kind`) | `none` 1、`spring` 2、`timed` 3(段 2 の `AnimationSpec`) | |
| `UiSpring`、`UiPropertyAnimation` | `response` 1、`damping_fraction` 2 / `property` 1、`animation` 2 | |
| `UiBinding` | `target` 1、`source` 2、`component` 3、`stages` 4、`mix_to` 5 | |
| `UiStage`(oneof `kind`)、`UiMap`、`UiClamp`、`UiRubber` | `map` 1、`clamp` 2、`rubber` 3 / `in0` 1 … `out1` 4 / `min` 1、`max` 2 / `min` 1、`max` 2、`range` 3 | |
| `UiLimits` | `max_nodes` 1(uint32) | `Welcome.ui_limits`(1.1。K2、2026-10-24) |
| `CursorId`、`CursorLook`、`CursorScope`、`UiNodeRef`、`DeclareCursor` | スケッチ 5.2 のまま(`CursorLook.image` は 1.3 の `key`、`UiNodeRef.slot` は `UiSlotId`) | おまけ。削ったら足さない |
| 注(K5) | `CursorId { value 1 }`、`CursorLook` oneof `kind` { `image` 1(bytes)、`tree` 2(`UiNode`) }、`UiNodeRef { slot 1、node 2 }`、`CursorScope` oneof `kind` { `everywhere` 1、`windows` 2(`WindowMatch`)、`hover` 3(`UiNodeRef`) }、`DeclareCursor { id 1、look 2、hotspot 3、scope 4、form 5、brightness 6 }` | 作った。`look` がなければ忘れる(ほかのフィールドは読まない)。`look` があれば `hotspot`、`scope`、`form`(0 でない)が要る。`brightness` の 0 は 1.0。kokeWM の検べは `KP/cursor.rs`(束の後の組で。64 の id、鍵 32 バイト、知らない画像は `UNKNOWN_IMAGE`、木はクライアントの場所と役割と縁とガラスなしの 64 ノードまで、NaN と無限は `INVALID`、明るさは 0–8、hotspot は ±256 にクランプ) |

#### T1.5 列挙の値(凍結)

| 列挙 | 値 |
|---|---|
| `DeclarationKind`(足す) | 4 `CURSOR`(おまけ。削ったら `reserved 4;`)、5 `IMAGE`(`DeclareImage` の断り)、6 `UI`(`ui_declare`、`ui_patch` の断り)。スケッチの 4–6 の順のまま |
| `DeclarationRefusal`(新) | 0 UNSPECIFIED、1 `INVALID`(上限か 4.3a の意味の表に反した。`detail` が何か)、2 `BUDGET`(4.11 の総予算。`detail` がどの予算か)、3 `UNKNOWN_IMAGE`(知らない画像の鍵。`image` が鍵)、4 `STALE`(場所の差分の `revision` が場所の今の宣言と違う。`slot` が場所。SDK は宣言し直す。CP-M6-0) |
| `UiRole` | 0 UNSPECIFIED、1 `CLOSE`、2 `MAXIMIZE`、3 `MINIMIZE`、4 `MOVE`、5 `RESIZE_EDGE`、6 `TITLE`、7 `CUSTOM`(スケッチ 5.3 のまま) |
| `UiIcon` | 0 UNSPECIFIED、1 `CLOSE`、2 `MAXIMIZE`、3 `RESTORE`、4 `MINIMIZE`(計画 4.3。状態で選ぶ値は作らない。計画 4.3a の「icon の切り替え」) |
| `UiEventKind` | 0 UNSPECIFIED、1 `CLICK`(左、右、中のどれかのボタンをそのノードの上で押して放した。スケッチの `PRESSED` を改名。1.5 の注) |
| `UiStyleState` | 0 UNSPECIFIED、1 `BASE`、2 `HOVER`、3 `PRESSED`、`reserved 4`(`INACTIVE`) |
| `UiDirection`、`UiAlign`、`UiJustify`、`UiGenericFamily`、`UiTextAlign`、`UiOverflow` | 計画 4.3 の proto の値(どれも 0 は UNSPECIFIED) |
| `UiAnchor`、`UiFit`、`UiBlend` | `NODE` 1、`WINDOW` 2、`SCREEN` 3 / `STRETCH` 1、`TILE` 2、`COVER` 3 / `NORMAL` 1、`ADD` 2、`SCREEN` 3、`MULTIPLY` 4 |
| `UiTrigger` | 1 `APPEAR`、2 `HOVER_ENTER`、3 `HOVER_LEAVE`、4 `PRESS`、5 `RELEASE`、6 `FOCUS_GAIN`、7 `FOCUS_LOSS`、8 `CLICK` |
| `UiStateAtom` | 1 `HOVERED`、2 `PRESSED`、3 `FOCUSED`、4 `MAXIMIZED`、5 `FULLSCREEN`、6–9 `SNAPPED_{LEFT, RIGHT, TOP, BOTTOM}`、10 `MOVING`、11 `RESIZING`、12 `URGENT`、13 `XWAYLAND`(注(2026-11-27): 段 5 で 14 `CAPTURED` を足した。judgment-log 144 章、追記「M8 の段 5(凍結の候補)」の T0 の注) |
| `UiMatchField`、`UiMatchKind` | `TITLE` 1、`APP_ID` 2 / `EXACT` 1、`PREFIX` 2、`GLOB` 3 |
| `UiProperty` | 1 `FILL`、2 `BORDER`、3 `COLOR`、4 `OPACITY`、5 `CORNER_RADIUS`、6 `SHADOWS`、7 `TRANSFORM`、8 `BACKDROP`、9 `LAYOUT` |
| `UiBindTarget` | 1 `OFFSET_X`、2 `OFFSET_Y`、3 `SCALE`、4 `SCALE_X`、5 `SCALE_Y`、6 `ROTATION`、7 `OPACITY`、8 `FILL_MIX`、9 `COLOR_MIX`、10 `SHADOW_MIX` |
| `UiInteraction`、`UiInputComponent` | `POINTER` 1、`PRESS` 2、`WINDOW_DRAG` 3、`WINDOW_RESIZE` 4 / `X` 1、`Y` 2、`LENGTH` 3、`VELOCITY_X` 4、`VELOCITY_Y` 5、`SPEED` 6 |
| `CursorForm` | 0 UNSPECIFIED、1 `REPLACE`、2 `DECORATE`(おまけ。スケッチ 5.2) |
| 注(K5) | `DeclarationKind` の 4 `CURSOR` と `CursorForm` の 3 つを入れた(作る判定。J-4532) |

- **`UiEventKind` と `UiEvent.button`**(J-3368): 今の組み込みのボタンは「左のボタンを押して放したとき」に働く(`KC/app/decoration.rs` の頭)。スケッチの `PRESSED` は押した瞬間に読めるので、役割のノードと同じ意味の `CLICK` に改め、どのボタンかは `button`(evdev の `BTN_LEFT` 0x110、`BTN_RIGHT` 0x111、`BTN_MIDDLE` 0x112。ほかのボタンは送らない)で渡す。凍結の後に列挙の値は足せない(段 4 まで待つ)ので、右クリックの menu の類が段 3 の中で書けるようにする。押しの始まりやドラッグの事象は足さない(Custom のノードの当たりはクリックだけ。計画 11 章の「ポリシーの overlay の入力の広げ」)。
- 知らない列挙の値は今までどおり厳しい変換で `BadEnum`(その FromPolicy を丸ごと捨てる)。

#### T1.6 新しいメッセージの一覧(段 3)

`FullscreenAction`、`ToplevelAction`、`ToplevelRequest`、`DeclareImage`、`ImagesEvicted`、`UiLimits`(K2)、`DeclarationRefusal`(列挙)と、1.4 と 1.5 の UI のメッセージと列挙の全部(A3 で作業者 2 の表と 1 つにした)。おまけを作るなら `CursorId`、`CursorLook`、`CursorScope`、`UiNodeRef`、`DeclareCursor`、`CursorForm`。

### T2. 段ごとの送り分け(S5 に段 3 の列を足す)

kokeWM の範囲は [2, 3]、ホストは [2, 3](J-273 の k = 2)。段 1 の列は外す(計画 1.2 の 3)。

| もの | 段 2 | 段 3 |
|---|---|---|
| `Welcome.ui_limits` | 送らない(K2) | 送る |
| `Request.toplevel` | 作らない。FloatingPolicy が**その場で**許す(期限を待たない。0 章の 2) | 送る |
| `Event.ui`、`Event.ui_state`、`Event.images_evicted` | 送らない | 送る |
| `RefusedDeclaration.reason`、`image`、`slot`、`DeclarationKind` の 4–6 | 送らない(段 3 の宣言は段 2 の接続では断るので、断りの知らせも段 2 の形) | 送る |
| ホストの `FromPolicy.declare_image` | 送らない。kokeWM は FromPolicy の読みで段を見て捨てる(WARN を種類ごとに 1 回、切らない。0 章の 3) | 送る |
| ホストの `Command.ui_declare`、`ui_patch`、`declare_cursor` | 送らない。kokeWM は `check::version` で断る(種類ごとに 1 回 WARN、切らない) | 送る |
| 注(K5) | C# の `TierGate.VersionOf` の `DeclareCursor` は 3(SDK のカーソルの API は C5)。kokeWM の `Command::version` も 3 | |
| Welcome での宣言の組 | UI の木を写しの既定の段(なければ非常の枠)に、カーソルを普通のカーソルに戻す(計画 3 の 45、3 の 63。A3)。窓ごとの組み直しの差分を捨てる。画像の置き場は消さない。前の段 3 の接続の `Event.ui` と `Event.ui_state` で送っていないものは捨てる | 組は前のまま(ADR-022 決定 15) |

- `tier::outgoing`(`KP/tier.rs`)は段 2 と 3 を同じ枝で送る(`version >= 2`)。段 3 の分は `version >= 3` の枝を足し、段 2 では `Request::Toplevel` と `Event::Ui`、`Event::ImagesEvicted` に `None`、`DeclarationsRefused` の段 3 のフィールドを外す。`None` の要求は app が作らない(上の 1 行目)ので、`outgoing` の `None` は守りの 2 重目。
- C# の `TierGate`(ADR-022 の追記 M4 の波 1 の 8)は、段 2 を選ばれた接続に段 3 の命令と `DeclareImage` を送らず、種類ごとに 1 回ログに書く(K3)。
  - 注(2026-10-23、K3。judgment-log 68.4): 作った(`TierGate.VersionOf` の `UiDeclare` と `UiPatch` は 3、`TierGate.Image`)。C# のホストは [1, 3] を話す(J-3742)。
  - 注(2026-10-23、CP-M6-2 の D3-1。judgment-log 69.3 の J-3788): 返事の命令(コールバックの `Reply.Run`、wire の `Reply.commands`)も、どの版でも同じ門を通る(前は段 1 でしか通らず、段 2 の接続に UI の命令が届いた)。

### T3. `Request::Toplevel` の状態の表(計画 4.3 の表を広げた。L0 の表の試験にする)

`Request::Toplevel { id, action }`。答えは `Reply.allow` と `Answer.along`。期限は `Activate` と同じ 100 ms(`KC/app/policy.rs` の `budget`)。表は上から見る。0 の行は kokeWM の門で、決定点に来る前に決まる。

| # | 状態 | きっかけ | 振る舞い | L0 の行の名(案) |
|---|---|---|---|---|
| 0a | — | handle が Inert(`closed` の後)か、その resource が消えた | wire の層で無視(4.4a)。決定点に来ない | `protocols::foreign_toplevel::tests::requests_on_a_closed_handle_are_ignored` |
| 0b | — | `ExportId` が今の窓に解けない(unmap の途中) | 何もしない | `a_request_for_a_window_that_went_does_nothing` |
| 0c | — | 求めが今の状態と同じ(最小化の窓に `set_minimized(true)`、最大化でない窓に `set_maximized(false)`、同じ出力で fullscreen の窓に `set_fullscreen`、fullscreen でない窓に `fullscreen = false`) | 聞かずに何もしない(状態の事象は変わらないので送らない)。ただし同じ窓の同じ種類の待っている求めは取り消す(行 6。来た答えは `AnswerDropped`)。`activate` と `close` はいつも求める(activate は最小化の戻し、群の切り替え、前に出すを含む) | `a_request_that_changes_nothing_is_not_asked` |
| 0d | — | FloatingPolicy の間(ホストがいない、GiveUp、手での退避) | FloatingPolicy がその場で許す(聞かない) | `floating_allows_at_once` |
| 0e | — | 段 2 の接続 | 作らず、FloatingPolicy がその場で許す(2 章) | `a_session_of_version_2_is_not_asked` |
| 0f | — | lock の間の `activate` | 聞かずに解除まで待つ(同じ窓の最新の 1 つだけ。xdg-activation の `until_unlocked` と同じ)。同じ窓の待っている `activate` の求めは取り消す(行 6。来た答えは `AnswerDropped`、`along` も捨てる)。解除のときに今の世界で求める。`close` と状態の変更は lock の間も求める(計画 4.3) | `an_activate_while_locked_waits_for_the_unlock` |
| 1 | 求めた | 期限の内に `allow = true` | `along` を先に当て(束。S7.5)、その後の世界で窓がまだあれば行う: `activate` は xdg-activation の許しと同じ手順(最小化を戻し、ポリシーの隠しを解き、前に出してフォーカス。群に隠れた窓は J-798 の例外でその出力を窓の群にする)、`close` は xdg の close、`set_minimized` は `SetMinimized`(遷移は遷移の規則の表の「最小化(クライアント)」の行。行き先は `set_rectangle` の手がかり。計画 W4)、`set_maximized` と `set_fullscreen` はクライアントの求めと同じ道(「大きさの状態(クライアント)」の行)。`along` が窓を消したら行わず `AnswerDropped` 注(2026-12-06、ユーザーの答え「KW1 で直す (Recommended)」。judgment-log 148.1 の J-12266、148.2 の J-12271、J-12276): 版 3 からのどの版でも、線を変えずに、許した `set_minimized(false)`(戻し。行 0c のとおり最小化した窓にだけ聞く)は、答えを当てる時に窓がまだ map されていれば `activate` と同じ手順で仕上げる(戻し、ポリシーの隠しを解き(前の素の戻しはしなかった)、窓のワークスペースを見せ、前に出してフォーカス。typing の規則なし)。その間に別の道で戻った窓も前に出してフォーカスする(ポリシーは最小化した窓で決めた)。map されていない窓(アプリがトレイに隠した窓)は前のまま `SetMinimized` だけ(`along` は当てるので、SDK の `ActivateGroup` が添えてあればワークスペースは切り替わる。戻しはその窓にフォーカスを渡さないが、切り替えはいつもどおりフォーカスを動かす: フォーカスの窓を隠せば、見せる窓のうち最後にフォーカスした窓へ移る。2026-12-07 の注、148.7 の J-12329。2026-12-12 に改めた、151 章の CP3 の段 N の FOCUS#8: 前は「どの窓にもフォーカスは行かない」と書いていた。行と KW1 は変えない。留める試験 `an_unmapped_windows_restore_leaves_the_focus_to_the_switch_along_it`)。この答えは m8-stage5-freeze 0 章の「段 2–4 の面と意味の読みは変えない」をこの行について覆す。留める試験(148.4): `app::policy::toplevel` の `an_allowed_restore_activates_while_its_window_is_mapped`、`app::policy::tests::tier3` の `an_allowed_restore_is_an_activation_after_its_commands`、`a_restore_answered_after_the_window_was_restored_still_activates_it`、`an_allowed_restore_answered_after_its_window_unmapped_restores_it_without_the_focus`。 | `allowed_after_its_commands`、`allowed_activate_of_a_hidden_group_switches_it`、`commands_that_close_the_window_drop_the_answer` |
| 2 | 求めた | 期限の内に `allow = false` | 行わない。`along` は当てる(`Activate` と `ActivateGroup` と同じ)。ポリシーは断って `along` に自分の遷移の `SetMinimized` を入れられる(`Reply.allow` は遷移を持たない) | `denied_applies_its_commands` |
| 3 | 求めた | 100 ms の時間切れ | FloatingPolicy が代わりに答える(許す)。後で来た答えは `AnswerDropped`(`along` も捨てる) | `late_answer_is_dropped` |
| 4 | 求めた | 種類の違う答え(`ManageReply`、`ActivateGroupReply` など) | 答えのないものとし、代わりの答え(許す)をその場で当てる(B9-02 のまま)。`along` は捨て `AnswerDropped` | `an_answer_of_another_kind_is_dropped` |
| 5 | 求めた | 答えの前に窓が消えた | 求めを捨て、来た答えは `AnswerDropped`(`along` も捨てる) | `the_window_went_before_the_answer` |
| 6 | 求めた | 同じ窓の同じ種類の次の求め(種類: activate、close、minimized、maximized、fullscreen) | 新しい求めが勝ち、古い答えは `AnswerDropped`。新しい求めが聞かれないとき(行 0c、0f)も古い求めは取り消す(時間切れでも FloatingPolicy の答えを当てない)。違う種類の求めは並んで待ち、答えの順に当てる 注(2026-12-06。judgment-log 148.2 の J-12272): 行 9 で解除を待つ許した戻しも、同じ窓の同じ種類の新しい求め(聞かれない行 0c の求めも)が取り消し、答えを `along` ごと捨てる(`AnswerDropped`)。解除を待つ枠は窓ごとに 1 つで、`activate` と戻しが分け合う(新しい `activate` か戻しが置き換える)。留める試験(148.4、148.7): `a_newer_request_cancels_a_waiting_one_of_its_kind`、`a_waiting_restore_and_activation_of_a_window_replace_each_other`、tier3 の `a_minimize_while_a_restore_waits_for_the_unlock_cancels_it`。 | `a_newer_request_of_the_same_kind_wins` |
| 7 | 求めた | 手での退避 | FloatingPolicy がその場で許す。退避の間の答えは捨て、`AnswerDropped` は送らない(決定 20) | `manual_failover_allows_at_once` |
| 8 | 求めた | ホストが切れた、GiveUp | 待っている求めは今の要求の規則のまま FloatingPolicy が答える(`Activate` と同じ。K2 で `app::policy` の切断の道と照らす) | `a_cut_host_leaves_floating_the_answer` |
| 9 | 許した | `activate` を当てる時に lock されていた | `along` と一緒に解除まで待つ(`Waiting::Allowed { along }`。S7.7)。待つ間に窓が消えたら `along` も捨て `AnswerDropped` 注(2026-12-06。judgment-log 148.2 の J-12272): 行 1 の注のとおり `activate` として仕上げる戻し(map された窓の許した `set_minimized(false)`)も、lock の間は同じく解除まで待つ(`Waiting::Allowed { action, along }`)。解除の時は待った動作で答えと同じに決め直す: map されている窓は `activate` として仕上げ(その間に戻った窓も)、その間に unmap された窓は戻すだけ。版 3 からのどの版でも。留める試験(148.4): tier3 の `an_allowed_restore_while_locked_waits_for_the_unlock_with_its_commands`、`a_restore_that_waited_for_the_unlock_of_a_window_that_unmapped_restores_it_without_the_focus`。 | `an_allowed_activate_waits_for_the_unlock_with_its_commands` |

- **typing の規則は当てない**(J-3369): xdg-activation の「打っている間は前に出さない」(`KC/app/activation.rs`、WF の focus-steal-prevent)は、クライアントが自分の窓を求めるときの守り。タスクバーの activate はユーザーがシェルを押した結果で、打っている窓から焦点を奪うのが求め。
- `set_fullscreen(output)` の `wl_output` は app が `OutputId` → `PolicyOutputId` に写す。知らない出力か消えた出力は `output` なし(窓の今の出力)。
- DefaultPolicy(K3)はどれも許し、`activate` の窓が今の群でなければ `along` に `ActivateGroup` を入れる(計画 3 の 11)。FloatingPolicy は許す(`KP/floating.rs` に `RequestKind::Toplevel` の枝)。 注(2026-12-06。judgment-log 148.2 の J-12275): SDK の DefaultPolicy(と `PolicyBuilder` の作ったポリシー)は、要求の世界が最小化と見せる窓の許した `set_minimized(false)` にも同じく `ActivateGroup` を入れる(kokeWM がそれを `activate` として仕上げるので。行 1 の注)。手で書いたポリシーと FloatingPolicy では、kokeWM の `activate` の手順が窓のワークスペースを見せる。
- 試験: L0 は `KC/app/policy/toplevel.rs`(仮。K2)の表、L2 は Fixture と試験のクライアントで 1–9 の行(許し、断り、時間切れ、窓の消え、GiveUp、段 2 の接続、lock)。
  - 注(2026-10-24、K2): 作った。`KC/app/policy/toplevel.rs` の `TaskbarAction`(app の側の型。契約の `ToplevelAction` への写しは bridge だけ)、`TaskbarRequests`(行 6 の置き換え、行 5 と 9 の忘れ、行 0f と 9 の解除待ち)と `State::{taskbar_request, ask_taskbar}`(`ExportId` → `WindowId` は `app::toplevel_list`、`WindowId` → `PolicyWindowId` は bridge)。行 0d、0e、3、4、7、8 は `Failover` の今の道(主が答えない間と段にない要求はその場で FloatingPolicy、時間切れ、種類違いの答えの差し替え)。行 1 の「`along` が窓を消したら」は、`along` にその窓の `Close` があれば行わず `AnswerDropped`(命令はその場で窓を消さないので、閉じる命令を消すことと見る)。L0 は `toplevel::tests` の 4 本(0c、5、6、0f と 9)、L2 は `app::policy::tests::tier3` の 6 本(1 と 2、0c と閉じる along、3 と 4、5 と 6、0e と 8、0f と 9)。行 7(手での退避)は `Failover` の主が答えない間と同じ道で、L2 の別の本を足していない。行 0a は W3 の wire の層。
  - 注(2026-10-24、CP-M6-2 の 2 回目の E2-1): 行 6 の取り消しを `ask_taskbar` の頭(行 0b の後、行 0c と 0f の前)の `TaskbarRequests::cancel_asked` にした。前は聞くとき(`asked`)だけが置き換え、変えない求め(行 0c)と lock の間の `activate`(行 0f)は古い求めを残し、その許しか時間切れの FloatingPolicy の許しが新しい求めと逆のことをしていた。取り消した求めの答えは「待っていない答え」の道で `AnswerDropped`(時間切れの代わりの答えは何もしない)。L0 は行 6 の 1 本を `cancel_asked` で書き直し、L2 は `tier3` に 3 本(変えない求めの後の許し、その時間切れ、lock の間の `activate` の後の許しと解除)を足した。
  - 注(2026-10-28、CP-M6-3 の前の直しの束の E2-3。作業者 FXR。judgment-log 73.1 の J-4054、J-4055): 行 1 の許した最大化と fullscreen の遷移は、同じ束の中で `along` の効果の後に、当てるときの STATE の規則で選ぶ(`bridge::Effect::StateTransitionByRules`)。前は `along` を当てる前の規則で選んだので、同じ答えの `SetAnimationRules` と `ResetDeclarations` がその操作の遷移に効かなかった(J-3840 の「クライアントの求めと同じ道」の規則の読みの時を改めた)。最小化は前から当てるときに選ぶ(`app::windows::visual`)。L2 は `app::policy::tests::tier3` の `the_commands_along_an_allowed_state_change_choose_its_transition`。

### T6. 互換の行列(計画 2.1 の 8、K5。S11 に M6 の列を足す)

#### T6.1 段の選び

| ホスト(Hello) \ kokeWM | M4–M5b([1, 2]) | M6([2, 3]) |
|---|---|---|
| M3([1, 1]) | 1 | 断る(`SessionError::Version`。ホストはいないものとして FloatingPolicy、Supervisor の起こし直しも同じ答えで GiveUp に届く) |
| M4–M5b(2、1) | 2 | 2(行列の (i)) |
| M6(3、2) | 2(行列の (ii)) | 3 |
| 段 3 だけ(3、3) | 断る | 3 |

- 注(2026-10-29、K5): 表のとおりに作った(`PROTOCOL_VERSIONS` = [2, 3]、C# の `PolicySession.Speaks` = [2, 3])。M3 の行の kokeWM の答えは `SessionError::Version`(WARN `cutting the policy host … a policy speaks protocol versions 1, kokeWM 2 to 3`)。試験は `compatibility.rs` の `every_host_and_kokewm_of_m2_to_m6_talk_at_the_highest_stage_they_share`(M2、M3、M4–M5b、M6、段 3 だけのホスト × M3、M4–M5b、M6 の kokeWM)。

- 表そのものは `compatibility.rs` の `every_host_and_kokewm_of_m2_to_m4_talk_at_the_highest_stage_they_share` に M6 の列と行を足す(名は `..._of_m2_to_m6_...` に)。

#### T6.2 行列の e2e と L2(計画 2.1 の 8 と PR-23 の行)

| 行 | 試験(案) | 層 |
|---|---|---|
| (i) 段 2 のホスト(M5b の SDK)× M6 の合成器 | `nested_stages::nested_tier2_host_on_tier3_compositor` | e2e |
| (ii) M6 のホスト × 段 2 の合成器(M5b の `main` のビルド) | `nested_stages::nested_tier3_host_on_tier2_compositor`。合成器は `scripts/tier1-subject.sh` と同じ形の `scripts/tier2-subject.sh`(M5b の `main` の commit を `git archive` で出してビルド。`KOKEWM_E2E_TIER2_BIN`) | e2e(全部の段の `#[ignore]`) |
| (iii) 段 3 → 2 → 3 の差し替え | `nested_stages::nested_tier_switch_3_2_3`(`KOKE_POLICY_HIGHEST_VERSION` を 3、2、3。UI の木が段 2 の Welcome で写しの既定の段(なければ非常の枠)に、カーソルが普通のカーソルに戻り、段 3 でまた宣言される。A3) | e2e と L2 |
| 手での退避からの戻り | `nested_tier_manual_failover_return` と L2 | e2e、L2 |
| 段 2 の接続の Welcome での戻し、旧 Custom の事象の破棄、段 2 に段 3 のどの命令も事象も送らない | `app::policy::tests::tier3::*`(L2) | L2 |
| 違う種類の答えと `along`、時間切れの後の答え | 3 章の 3、4 の L2 | L2 |
| 退避の間の画像と木の更新、戻った後の当て直し | `app::policy::tests::tier3::images_and_trees_while_handed_over` | L2 |

- 注(2026-10-29、K5): e2e を作った(`crates/kokewm/tests/e2e/nested_stages.rs`): (i) `nested_tier2_host_on_tier3_compositor`(`E2E_FULL`。M5b の SDK の代わりに今の既定のホストを `KOKE_POLICY_HIGHEST_VERSION=2` で段 2 に限る: M4 の (i) と同じ形。J-4618)、(ii) `nested_tier3_host_on_tier2_compositor`(`E2E_FULL_IGNORED`。合成器は `scripts/tier2-subject.sh` が M5b の最後のコミット d6210da を `git archive` でオフラインにビルドしたもの。`main` は M3-0 のままで M5b はまだ入っていないので、「M5b の `main` のビルド」は `main` に入る M5b の木と読んだ。J-4617。`KOKEWM_E2E_TIER2_BIN`)、(iii) `nested_tier_switch_3_2_3`(`E2E_FULL`。前の `nested_tier_switch_keeps_hidden_windows` を置き換えた。段 2 の Welcome で kokeWM の UI に戻り(INFO `kokeWM's own UI applies`)、段 3 でまた宣言され、隠れた窓は隠れたまま。既定のポリシーはカーソルを宣言しないので、カーソルは普通のまま)、手での退避からの戻り `nested_tier_manual_failover_return`(`E2E_FULL`)、`nested_policy::nested_policy_ui_hot_reload`(`E2E_FULL`。ホットリロードの 1 つの束で UI が 1 回だけ変わる)。L2 は `app::policy::tests::tier2::hosts_of_stages_3_then_2_then_3_lose_no_hidden_window`(前の 2 → 1 → 2 を置き換えた)と `a_host_of_the_first_stage_alone_is_refused_and_the_groups_stay`。

#### T6.3 段 1 に依る今の試験の行き先(k = 2。5c089bc で数えた)

| 今のもの | 場所 | M6 で |
|---|---|---|
| `PROTOCOL_VERSIONS` = [1, 2] と試験 | `KP/session.rs:18, 502` | [2, 3] |
| ホストの範囲 [1, 2]、`KOKE_POLICY_HIGHEST_VERSION` の 1 と 2 | `CS/Koke.Policy.Host/PolicySession.cs:50`、`PolicyHost.cs:66, 154` | [2, 3]、2 と 3 |
| 段 1 の変換(`world_of_version_1`、`request_of_version_1`、`event_of_version_1`、`hidden_by_group` の段 1 の使い、World の変換の `#[allow(deprecated)]`)と C# の段 1 の写し(`WireMapping`、`Warmup` の `#pragma`) | `KP/tier.rs`、`KP/wire/convert.rs`、`CS/` | 外す(J-273)。`World.pointer` はスキーマに deprecated のまま残る(決定 5) |
| e2e `nested_stages::nested_stage1_host`(煙) | `scripts/e2e-tiers.sh:41` | 「段 1 のホストは断られ、FloatingPolicy が決め、合成器は落ちない」に書き直す(煙に残す)。名は `nested_stage1_host_is_refused` |
| e2e `nested_stages::nested_tier_switch_keeps_hidden_windows`(2 → 1 → 2) | `E2E_FULL` | (iii) の 3 → 2 → 3 に置き換える(隠れた窓の見方は 3 → 2 → 3 でも見る) |
| e2e `nested_tier2_host_on_tier1_compositor`、`scripts/tier1-subject.sh`、`KOKEWM_E2E_TIER1_BIN` | `E2E_FULL_IGNORED`、`scripts/check-gpu.sh:159, 169` | M6 のホスト [2, 3] と M3 の合成器 [1, 1] は重ならないので、(ii) の段 2 の合成器に替える(`tier2-subject.sh`)。段 1 の合成器の build は外す |
| 適合のベクトルの段 1 の筋書き(`conformance/*.json` で `"stage"` のないもの) | `crates/koke-policy/tests/conformance/vectors.rs:119` | 段 2 で迎えて回せるか(段 1 の World の形に依る期待がないか)を K3 で照らし、回せないものは凍った記録として残して回さない(開いた点。J-3370) |
| C# `TheHostSpeaksVersion1`、`AWelcomeWithAnyVersionTheHostSpeaksStartsThePolicyAtIt`(1–3) | `CS/Koke.Policy.Tests/SessionTests.cs:212` | 2–3 に |

- 注(2026-10-29、K5。J-4611–J-4613): 行ごとに: `PROTOCOL_VERSIONS` は [2, 3](`this_kokewm_speaks_versions_2_and_3`、`a_host_of_version_1_alone_is_refused`)。ホストは [2, 3]、`KOKE_POLICY_HIGHEST_VERSION` は 2 か 3。`tier::outgoing` の段 1 の変換と app の段 1 のホストを迎える道(群を `hidden_by_policy` に)を外した。**残した**: 契約の `World.pointer` と prost の変換の `#[allow(deprecated)]`、C# の `WireMapping` と `Warmup` の段 1 の世界のポインタの読み(kokeWM の [2, 3] は送らないので働かない。契約の型から外すと 30 ほどの構築と多くの試験の世界に及び、振る舞いは変わらない。J-4612)、C# の `TierGate` と `GenerationalPolicy` の版で分ける道(版の数の一般の道。xunit は明示の [1, 3] で回す)。e2e `nested_stage1_host` は `nested_stage1_host_is_refused`(煙。段 1 の Hello を書く sh の偽のホスト)、`nested_tier_switch_keeps_hidden_windows` は `nested_tier_switch_3_2_3`、`nested_tier2_host_on_tier1_compositor` と `scripts/tier1-subject.sh` は `nested_tier3_host_on_tier2_compositor` と `scripts/tier2-subject.sh` に。適合のベクトルの段 1 の 14 本は段 2 で回す形に書き直した(世界の `pointer` を後に続く `manage` の要求と `press` の段へ。`"stage": 2`。J-4613)。C# の `TheHostSpeaksVersions2And3`。

### T7. 凍った記述子と互換の試験

- `proto/kokewm/policy/v1/frozen/tier3.binpb`(段 3 の凍結の候補。K5 の木のスキーマ。作り方は同じディレクトリの `README.md`)。最後の凍結までに段 3 の面を変えたときだけ作り直す。
  - 注(2026-11-07、K5 の最後の凍結。judgment-log 92.8 の J-5355–J-5357): **最後の凍結**。候補(aef7335b)の後の `proto/` の変更は d5ca51d の `DeclareCursor` の注だけ(J-4661。記述子はソースの情報を持たない)。候補と同じ作り方(`protoc` 36.1)で作り直した記述子は候補とバイトまで同じ(31,014 バイト、SHA-256 `b91d97ed837fda94b615173064e8641ddd3782c5915c0b035daa5ad29fa31be5`)なので、`tier3.binpb` は作り直さず候補をそのまま最後の凍結とした。これからは作り直さない(`tier1.binpb`、`tier2.binpb` と同じ)。互換の試験(下の 2 つの項と T6.2 の e2e)は `m3` の bb8cf07a で名で全部通った(`m6-stage3-freeze.md` の 5 章の注)。
- `crates/koke-policy/tests/compatibility.rs`: 凍った段 1–3 の全部が今のスキーマに同じ形であること、段 3 の記録が段 2 の記録を全部持つこと(`Command` と `Event` の 100、101 は段 3 のフィールドが取った)、段 3 の入口の番号と名と `reserved 102 to 199`、段 3 の写しのスキーマで壊す変更が落ちること、互換の行列(T6.1)。
- C# の `Tier3FixtureTests` と Rust の `tier3_fixtures.rs` が段 3 の wire の見本(m6-stage3-freeze 4 章。見本 14 `declare-cursor` を含む 25 のファイル)を同じに読む。

### T8. ADR-022 の決定の確定(M6 の完了で)

- 決定 12(UI の木): m6-plan 4.3 と 4.3a、ADR-031 の決定 30–46 のとおり。段 3 は `Event` と `Command` の 100、101 を使い、102–199 は UI の木の次の段へ残る。ポリシーの overlay の場所は段 4(`UiDeclare` の 3 を予約)。
- 決定 13(`Request::Toplevel`): T3 の表のとおり。`set_rectangle` は要求でない(`ToplevelAction` の 6 を予約。m6-plan 12 の 6)。
- 決定 14(画像とカーソル): 画像の鍵は寸法とスケールを含む SHA-256、置き場は世代とホストの起こし直しをまたぐ、`ImagesEvicted` と `UNKNOWN_IMAGE` で送り直す(m6-plan 3 の 52、4.10)。カーソルは T0 の 1。飾りは普通のカーソルの下(m6-plan 12 の 27)。クリックの波紋は入れない。
- 決定 17 の段 3 の分: 上限と予算は m6-plan 4.3、4.11 と `KP/ui/limits.rs`、`KP/cursor.rs`。断りは `DeclarationsRefused` の `reason`、`image`、`slot`(T1.1)。
- 追記(2026-10-29、K5): どれも凍結の候補で実装と照らした(T7)。確定は M6 の完了(最後の凍結は再関門 R の後)。

### T9. 凍結の候補で開いたままのもの

- カーソルの app の側(`Declared.cursors` を当てる、範囲の優先、描き方)は C2–C5(4a と 4b)。それまで kokeWM は段 3 の `DeclareCursor` を束で段の門に通して `Declared.cursors` に並べるだけで、app はそれを読み飛ばす(`Held::take` の `cursors: _`): `CursorDeclarations::apply` の検べも `DeclarationsRefused`(kind `CURSOR`)の断りもまだ働かず、カーソルは普通のまま。`Held` に当てて断りを返すのは統合か C2(K5 の見直し)。 注(2026-10-29、波 4a の統合。judgment-log 81.6 の J-4653): 統合では結ばず、描く道と一緒に 4b の C3 が結ぶ(`Held` に `Declared.cursors` を当てて `CursorDeclarations::apply` の断りを返し、C2 の `State::declare_policy_cursor` に渡し、C2 の仮の型をこの契約の型に寄せる)。今結ぶと置き換えのカーソルが普通のカーソルを隠して何も描かないため。 注(2026-10-30、波 4b の作業者 C34。judgment-log 82 章の C34 の節): 結んだ。`Declared.cursors` は `Declarations::take_cursors` が `CursorDeclarations::apply` で検べ(断りは kind `CURSOR` の `DeclarationsRefused`)、手での退避の間は `Held.cursors` が同じく検べて持つ(断りはログだけ。UI と同じ)。app は契約の組に従う(`State::follow_policy_cursors`: Reset、GiveUp、段 2 の Welcome で空、戻りで退避の間の組)。C2 の仮の型は契約の型に寄せた。描くのは同じ作業のタイルの合成(m6-plan 5 章の C3 の行)。J-4630 の (2) の木の窓の題と app id の文字は、カーソルの木が文字を描かない(C4)ので見えない(断らない)。
- K5 の検証(J-4629、J-4630): kokeWM が鍵の間や窓の map まで持つ答え(許した activation、ext-workspace の切り替え)は、後で捨てられれば `AnsweredUi` の最後の 64 から外れていることがあり、後で当たればその `along` の UI の命令が後の束より後に当たる。負の `brightness`(0 にクランプされて 1.0)と、カーソルの木の窓の題と app id の文字は R の前に決める。 注(2026-10-30、FX5B。H4-C1): C# のホストは UI の命令を答えの前の別の `Commands` で送るようになったので(T0 の 3 の注)、SDK のホストではこの順の穴も 64 の限りもない。契約は答えの UI を断らないので、SDK の外のホストには残る(kokeWM の側の `STALE` はユーザーの決め)。 注(2026-11-07、K5 の最後の凍結。judgment-log 92.8 の J-5358): 負の `brightness` とカーソルの木の窓の題と app id の文字は、凍結の候補の読みのまま凍結した(kokeWM は負の明るさを 0 にクランプして 1.0 と読み、窓の文字は描かずに断らない。SDK はどちらも作るときに断る: J-4740、J-4741)。kokeWM の側で `INVALID` にすると、今の段 3 のホストが送れる宣言を後から断ることになり、凍った段の意味を変える。
- e2e の (ii) は全部の段でだけ回る(`#[ignore]`)。M5b を `main` に入れるときに、`scripts/tier2-subject.sh` の commit をそのマージの木に合わせるかを見る(J-4617)。

## 追記: M7-0 の段 4 の表の案(2026-11-07、指し示し)

- M7 の計画の第 1 版(`docs/design/m7-plan.md` の 5 章)と段 4 の凍結の表の案(`docs/design/m7-stage4-freeze.md`)を書いた(judgment-log 94 章の J-5500–J-5502)。この ADR の決定は変えていない。凍結の候補(M7 の F)で表をこの ADR の追記に移す(T1–T9 と同じ形)。
- 番号: 段 4 の UI でない命令は `Command` の 20 から、事象は `Event` の 14 から、`FromPolicy` は 7(`DeclareShader`)。T8 が UI の木の次の段へ残した `Command` と `Event` の 102–199 は、段 4 が UI の命令と事象を足さないので予約のまま。
- 決定 4 の範囲の行の案: kokeWM [2, 4]、ホスト [3, 4](M7 の F で決めてこの ADR に追記する)。 注(2026-11-15、F の 2 段目の作業者 FREEZE): 出荷のホストは [2, 4](J-6272)。どちらを決定 4 の行にするかはユーザーの問い A10 で開いたまま(下の追記「M7 の段 4(凍結)」の T0 の 2 と T6)。 注(2026-11-16、最後の凍結の作業者 FREEZE): ユーザーは A10 に勧めのとおり答えた: 決定 4 の行は kokeWM [2, 4]、ホスト [2, 4](出荷のまま。下の追記の T10)。
- T8 の「ポリシーの overlay の場所は段 4(`UiDeclare` の 3 を予約)」: 段 4 も overlay の場所を足さない案(ユーザーの 2026-10-23 の「デコレーションだけ」の答え。J-5373)。`UiDeclare` の 3 は予約のまま。足すならユーザーの決め。段 4 の凍結の候補でこの文に注を付ける。 注(2026-11-15、F の 2 段目の作業者 FREEZE): 付けた(下の追記の T8)。
- 決定 15 の「組み込みの既定」は、段 4 の接続では最後に良かった宣言の写しの既定の段と読む(ADR-032 決定 13。凍結の表の 3 章)。段 3 のホストの段 2 の `Effect` は、写しの既定の段の `stands_for` の効果に写す(凍結の表の 2 章)。
- 段 3 の意味の読み(J-4630 の (1)(2)。T9 の注)は段 3 の接続では凍ったまま。段 4 の接続でだけ `INVALID` にする案(J-5502)。 注(2026-11-07、M7 の 2 回目の作業者 JN。judgment-log 97.5 の J-5755、J-5756): 段 4 の接続で作った(負の明るさと、カーソルの木の窓の題と app id の文字が `INVALID`。`frozen/tier3.binpb` は変えていない)。
- 決定 8 の 2 文の一部置き換え(ADR-032 決定 2)は段 4 の凍結で(前のとおり)。

## 追記: M7 の段 4(凍結。候補は 2026-11-15、M7 の F の 2 段目の作業者 FREEZE。最後の凍結は 2026-11-16、最後の凍結の作業者 FREEZE)

m7-plan 6 章の F で、段 4(ADR-032 の決定 4–9、12–16 の契約の面と、決定 17 の段 4 の分)を凍結の候補にした。凍結の表は `docs/design/m7-stage4-freeze.md`(1–3 章と 6 章。M7-0 で書き、CP-M7-0 と抜けの確かめで確定し、波 E、S、O、G の作業者の注を持つ。頭を「案」から「凍結の候補」にした)。段 3 の追記と違い、表をここへ写さず、T1–T3 と T6 はその文書の章を指す(表は約 1,000 行で、写すと 2 つの写しが分かれる。コードの注の「m7-stage4-freeze 1.5」などはそのまま効く)。4 章(wire の見本)と 5 章(凍結と互換の試験)もその文書に残る。決めたところは judgment-log 115.1。**ユーザーの問い(F の scout-plan 5 章の A1–A10)の答えの前に作った候補**で、答えが面か表の文を変えれば R の前に直して作り直す(T9)。最後の凍結は再関門 R の後(CP-M7-R)。凍結の候補の後に段 4 の面に足すものが見つかったら、足す前にユーザーに聞く。

注(2026-11-16、最後の凍結の作業者 FREEZE): ユーザーが 2026-11-16 に A1–A12 に答え(出どころ U。judgment-log 117 章)、段 4 は**凍結**した(T10)。下の T0–T9 は候補の時の文のまま残し、答えで変わったところに日付の注を付けた。

### T0. この候補で決めたこと

1. **面は今の `PROTO` のまま**(edb1c816。最後の変更は 43fcd97b)。候補の前に面を足さない(A の問いの勧めはどれも足さない)。生成したコード(prost と C#)と見本は変えていない。 注(2026-11-16、最後の凍結): 面に足したものはない。wire の変更は A9 の `OverviewBody` の `reserved 6;` だけ(T10)。
2. **段の範囲**: kokeWM は [2, 4](`KP/session.rs` の `PROTOCOL_VERSIONS`)、出荷するホストは [2, 4](`PolicySession` の `ProtocolVersion = 4, MinProtocolVersion = 2`。J-6272)。M7-0 の追記の案の「ホスト [3, 4]」と違う。どちらを決定 4 の行にするかはユーザーの問い A10(開いたまま。勧め: 出荷の [2, 4]。[3, 4] にすると M5b の合成器([1, 2])と話せなくなり、`nested_tier3_host_on_tier2_compositor` が壊れる)。互換の試験は両方の Hello を留める(T6)。 注(2026-11-16、最後の凍結): A10 は勧めのとおり、出荷の [2, 4] が決定 4 の行(T10)。
3. **1 MiB を越える宣言の組**: 段 4 でも `Commands.continues` を足さない(凍結の表 7 章の 4。既定のパッケージの開く束は 27,048 バイト)。
4. **段 3 の意味の読み**は段 3 の接続では凍ったまま、段 4 の接続でだけ `INVALID`(J-5502、J-5755、J-5756。M7-0 の追記の注)。
5. **削った物はない**: 計画 12 の 5 の削る順は契約の面に使わなかった(G6 の `ShaderFill` は `UiFill.shader_fill = 4`)。段 4 のメッセージの予約は `OverviewNode` の 6(段 5 の UI のノードのため。J-5557)だけ。 注(2026-11-16、最後の凍結): A9 で `OverviewBody` の 6(案の `ends_on_output_change`)も予約にした。こちらは削った番号で、後の段も使わない(`OverviewNode` の 6 は後の段のために取っておいた番号)。

### T1. 凍結の表(段 4 で足すもの)

凍結の表 1 章(1.1 契約の入口、1.2 中間形と効果、1.3 simulation、1.4 概観のモード、1.5 シェーダ、1.6 列挙の値、1.7 上限)。入口の番号: `Command` の 20–24(`declare_effect`、`declare_simulation`、`set_simulation_rules`、`declare_overview`、`overview`)、`FromPolicy.declare_shader = 7`、`Event` の 14、15(`shader_rejected`、`overview_custom`)、`Welcome.declaration_limits = 3`、`AnimationSpec.user_effect = 7`、`RefusedDeclaration` の 7、8(`declared_id`、`shader`)、`Activate.mode = 4`、`ActivateGroupRequest.mode = 4`、`UiFill.shader_fill = 4`。列挙の足し: `AnimationTrigger` の 4–6、`DeclarationKind` の 7–11、`DeclarationRefusal` の 5、6。段 3 のメッセージと列挙に段 4 が足したものはこれだけ(`compatibility.rs` の `the_fourth_stage_holds_its_entries`)。`Command` と `Event` の 102–199 は UI の木の次の段へ予約のまま(段 4 は UI の命令と事象を足さない)。

### T2. 段ごとの送り分け(T2 に段 4 の列を足す)

凍結の表 2 章。

### T3. 宣言の組と写し

凍結の表 3 章(決定 15 の「組み込みの既定」は、段 4 の接続では最後に良かった宣言の写しの既定の段。ADR-032 決定 13)。

### T6. 互換の行列(T6 に M7 の列を足す)

凍結の表 6 章。6.1 は Hello の (4, 3) と出荷の (4, 2) の両方の行を持ち(注で問い A10)、試験は `compatibility.rs` の `every_host_and_kokewm_of_m2_to_m7_talk_at_the_highest_stage_they_share`(J-7583)。6.2 は edb1c816 の実の試験の名の列を持つ(L2 の `app::policy::tests::tier4_matrix` の 5 つの始め × 4 つの接続、e2e の `nested_m6_copy_first_start`、`nested_tier4_host_without_default_package`、`nested_m6_skel_policy_on_sdk4`、`nested_m7_m6_m7_round_trip`)。(i)–(iii) の e2e(`nested_tier3_host_on_tier4_compositor`、`nested_tier4_host_on_tier3_compositor`、`nested_tier_switch_4_3_4`)は F の 2 段目が作った(`nested_stages_tier4.rs`。judgment-log 115.9 の J-7772。J-7744 の留めは CP-M7-R で裏返した、116.10 の J-7842)。

### T7. 凍った記述子と互換の試験

- `proto/kokewm/policy/v1/frozen/tier4.binpb`(段 4 の凍結の候補。作り方は同じディレクトリの `README.md`: `protoc` 36.1、`--include_imports`、ソースの情報なし)。45,573 バイト、SHA-256 `266dc366e8daa91c4047a325db51b9700ff65e51b0158a066b1ff96d412e1c05`。2 回作って同じバイト。同じ作り方で `tier3.binpb` の元のスキーマから作り直すと `tier3.binpb` とバイトまで同じ。**R の最後の凍結は今のスキーマで作り直して候補とバイトを比べる**(M6 の 89256fc3 の形)。同じなら候補をそのまま、違えば作り直したものを最後の凍結にし、この行を直す。 注(2026-11-16、最後の凍結): A9 の予約でバイトが変わり、作り直したものを最後の凍結にした: 45,579 バイト、SHA-256 `3a8ca5102f633c22357b03dda339c94ad90f0bc9cd10780d69f0d942f0612f7b`(2 回作って同じバイト。同じ作り方で 2125750e の `PROTO` から作ると候補とバイトまで同じ)。
- `crates/koke-policy/tests/compatibility.rs`: 凍った段 1–4 の全部が今のスキーマに同じ形であること、段 4 の記録が段 3 の記録を全部持つこと(`the_fourth_stage_keeps_the_third`。`Command` と `Event` の 102–199 は予約のまま)、凍結の表の段 4 の入口と値がどれも記録にあり、段 3 のメッセージと列挙に足したものは表のものだけ(`the_fourth_stage_holds_its_entries`)、今のスキーマの段 4 の入口と新しいメッセージの形(`the_fourth_stage_s_entries_are_the_freeze_table_s`)、段 4 の写しのスキーマで壊す変更が落ちること(`declare_effect = 20` を消す、`ShaderRejection` の値の番号を替える、`DeclareOverview.revision` を oneof に移す。`ShaderRejection` に値を足すのは通る)、互換の行列(T6)。 注(2026-11-16、最後の凍結): 凍った予約の番号を新しいフィールドが取ってよいのは、段が後の段のために取っておいた番号(`Command` と `Event` の 100–199、`UiDeclare` の 3、`OverviewNode` の 6)だけになった。ほかの予約の番号(`OverviewBody` の 6 も)は予約のまま(決定 1)で、段 4 の壊す変更に `OverviewBody` の 6 を使うフィールドを足した。
- C# の `Tier4FixtureTests` と Rust の `tier4_fixtures.rs` が段 4 の wire の見本(凍結の表 4 章。17 のファイル)を同じに読む。

### T8. ADR-022 の決定の確定(M7 の完了で)

- 決定 12(UI の木): 段 3 の追記の T8 の「ポリシーの overlay の場所は段 4(`UiDeclare` の 3 を予約)」に注: **段 4 も overlay の場所を足さなかった**(ユーザーの 2026-10-23 の「デコレーションだけ」の答え。J-5373)。`UiDeclare` の 3 は予約のまま、段 4 は UI の命令と事象を足さず、`Command` と `Event` の 102–199 も予約のまま。予約を保つかはユーザーの問い A8(勧め: 保つ)。足すなら段 5 で、ユーザーの決め。 注(2026-11-16、最後の凍結): A8 は勧めのとおり、`UiDeclare` の 3 は予約のまま(段 5 へ)。
- 決定 15(宣言の組): 段 4 の接続の「組み込みの既定」は写しの既定の段(T3)。
- 決定 17 の段 4 の分: 上限と予算は凍結の表 1.7 と `KP/limits.rs`(`DeclarationLimits` を段 4 の Welcome で知らせる)。断りは `DeclarationsRefused` の `declared_id`、`shader` と `DeclarationKind` の 7–11、`DeclarationRefusal` の 5、6(T1)。
- 決定 8 の 2 文の一部置き換え(ADR-032 決定 2)は段 4 の最後の凍結で(前のとおり)。
- 追記(2026-11-15、FREEZE): どれも凍結の候補で実装と照らした(T7)。確定は M7 の完了(最後の凍結は再関門 R の後)。

### T9. 凍結の候補で開いたままのもの

- **ユーザーの問い A1–A10**(F の scout-plan 5 章。答えは出どころ U として judgment-log に記録する)。候補はどれも今の形で作った。答えが記録のバイトを変えうるもの: A3(面を足す束: J-6256 の閉じる相と OPEN の向き、F1 の出力の尺度、S4/F1 のキーのきっかけ、S1 の OPEN による背景の α。勧め: どれも足さず段 5 へ)、A8(`UiDeclare` の 3 の予約。勧め: 保つ。保てば変わらない)、A9(`OverviewBody` の 6。勧め: `reserved 6;`。採れば作り直す)。表の意味の文を変えうるもの: A1(断った鍵も接続ごとの 1,024 に数え、越えたら `BUDGET`。勧め (b)。凍結の表 1.5、1.7)、A2(ホットリロードの 64 の版の壁。勧め: 今の宣言が名指す鍵と検査中の鍵だけを数え、`ResetDeclarations` で他を忘れる)、A4(Reach の上限 2,048。勧め: そのまま)、A10(T0 の 2)。文だけのもの: A5(見本 1 に規則がない。勧め: 受け入れて表の文を直す)、A6(文言の束。勧め: 候補で 1 コミットに)、A7(H4-C1 の `STALE` を段 4 に入れない。勧め: 入れない)。
- judgment-log 付録 A の **GPLv3 §7 の例外の問い**(scout-plan 5 章の C1。SDK、Wire、`.proto`、既定のパッケージ、skel、ABI の GLSL の頭、シェーダの見本)。候補のバイトも振る舞いも変えない。マージの前に答えをもらう。 (2026-12-10)MIT にした: ADR-001 の 2026-12-10 の追記、judgment-log J-12537、J-12547。 (2026-12-12)C1 の答えは MIT で、§7 の例外ではなかった。§7 の追加の許可は別の問い(judgment-log J-12553)で、ユーザーが 2026-12-10 に付けると答え、`LICENSES/kokeWM-policy-exception.txt` に書いた(ADR-001 の 2026-12-10 の追記の 5、judgment-log 151 章の CP3 の段 UL)。
- 凍結の表 6.2 の (i)–(iii) の e2e は F の 2 段目が作り、統合が 6.2 の「実の試験」の列を直した(J-7772)。注(2026-11-16、CP-M7-R。judgment-log 116.16 の J-7906、J-7911): R の作り直しは候補とバイトまで同じ(J-7685 を閉じた)。開いたままのユーザーの問いに A11(CXR3-1: シェーダが描けないときの `EffectBody.fallback` の意味。表の意味の文を変えうる)と A12(AU-C-2: 「窓を群へ送る」。足せば面が変わる。A3 と一緒に)が加わった。
- 注(2026-11-16、最後の凍結の作業者 FREEZE): ここに開いていた問いは全部答えが出た(A1–A12。C1 は今は決めない、という答え。T10)。段 4 の凍結に開いたものは残らない。

### T10. 最後の凍結(2026-11-16)

- **凍結**: ユーザーの 2026-11-16 の答え(出どころ U。judgment-log 117 章)の後、段 4 の面と凍結の表の意味を凍結した。凍結の表 `docs/design/m7-stage4-freeze.md` の頭を「凍結の候補」から「凍結」にした。
- **記録**: `frozen/tier4.binpb` は 45,579 バイト、SHA-256 `3a8ca5102f633c22357b03dda339c94ad90f0bc9cd10780d69f0d942f0612f7b`(T7 の注。作り方は `frozen/README.md`)。これからは作り直さない。段 4 の面に足すものは段 5 で。
- **wire の変更**: A9 の `OverviewBody` の `reserved 6;` だけ。
- **表の文で入れた答え**: A1(接続の知っているシェーダの鍵は断った鍵も含めて 1,024 まで、越える新しい鍵は `DeclarationsRefused(SHADER, BUDGET)`)と A2(受けたシェーダの版の 64 は今の宣言が名指す鍵とまだ検べている鍵だけを数え、`ResetDeclarations` はほかを忘れる。名指す鍵には前の版、走っている効果と塗りの鍵、前の `ResetDeclarations` の後に宣言した鍵も入る)は凍結の表 1.5 と 1.7 の日付つきの条件。A11(効果の始めに利用者のシェーダが今描けなければ `EffectBody.fallback`、なければ即時。フレームの予算越えと走る効果の途中の隔離は同じ効果をシェーダなしで描く)は 1.2 と 1.5 の行と `PROTO` の注。A5(既定のパッケージは `SetAnimationRules` を宣言しない)は 4 章の 1 行目。A6 の文言の束は意味を変えずに直した。A10 は出荷の [2, 4](T0 の 2)。A4 の `Reach`(simulation)2,048 はそのまま。A7: H4-C1 の `STALE` は段 4 に入れない(J-4878)。
- **段 5 へ回したもの**: A3(面を足す束: J-6256 の閉じる相と OPEN の向き、F1 の出力の尺度、S4/F1 のキーのきっかけ、S1 の OPEN による背景の α。段 5 まで既知の違い)、A8(`UiDeclare` の 3 の overlay の場所。予約のまま)、A12(概観の「窓を群へ送る」。U の J-3454、ADR-032 決定 15)。
- **記録だけ**: C1(GPLv3 §7 の例外)はユーザーが「たぶん後で MIT とかにする」と書いた。今は決めず、何も変えず、マージを止めない。 (2026-12-10)MIT にした: ADR-001 の 2026-12-10 の追記、judgment-log J-12537、J-12547。 (2026-12-12)C1 の答えは MIT で、§7 の例外ではなかった。§7 の追加の許可は別の問い(judgment-log J-12553)で、ユーザーが 2026-12-10 に付けると答え、`LICENSES/kokeWM-policy-exception.txt` に書いた(ADR-001 の 2026-12-10 の追記の 5、judgment-log 151 章の CP3 の段 UL)。
- 決定 8 の 2 文の一部置き換え(ADR-032 決定 2)と決定の確定(T8)は M7 の完了(`main` へのマージ。ユーザーの承認)で。(2026-11-20 にした。ユーザーの答え Q2 の (a) とマージの承認。J-8260、J-8279)

## 追記: M8 の段 5(表の案。2026-11-20、M8 の段 K、指し示し)

- M8 の計画(`docs/design/m8-plan.md` の 4 章)と段 5 の凍結の表の案(`docs/design/m8-stage5-freeze.md`)のとおり、段 5 の面を `PROTO` に足し、koke-policy と kokeWM と C# のホストに配管した(段 K の作業者 K1 と K2。judgment-log 123.3 の J-8471–J-8496、123.4 の J-8497–J-8508)。この ADR の決定は変えていない。凍結の候補(M8 の F)で表をこの ADR の追記に移す(T1–T10 と同じ形)。
- 足したもの: 今のメッセージの空いた番号へのフィールドと列挙の値(`UiStyle.text_shadows = 36`、`DeclareCursor.live = 7`、`OverviewAction.send_window = 9`、`OverviewInput.on.drop = 5`、`WindowChanged.overview = 4`、`UiProperty` の 10、`UiBindTarget` の 11、`UiInputComponent` の 7)と新しいメッセージ 4 つ(`UiTextShadows`、`UiTextShadow`、`CursorLive`、`OverviewSend`)。新しい命令、事象、要求、`DeclarationKind`、Welcome のフィールドはない。`Command` と `Event` の 102–199、`UiDeclare` の 3、`OverviewNode` の 6 は予約のまま(`KEPT_FOR_LATER` は変えない)。段 K の確かめ手 CP-M8-1 が、取り込みの後の HEAD の記述子が凍った `tier4.binpb` とバイトで同じで、段 K の差が表の足しだけなことを `protoc` 36.1 の記述子で照らした(123.5 の J-8509)。
- 決定 4 の範囲の行の案: kokeWM [2, 5](`KP/session.rs`)、出荷のホスト [2, 5](`CS/Koke.Policy.Host/PolicySession.cs`)。k = 2 のまま。Welcome の上限は版 4 と同じ(足さない)。版 4 以下の接続の段 5 の部分は `NotInVersion`(種類ごとに 1 回 WARN、切らない)、段 5 の事象のフィールド(`WindowChanged.overview`)は送らない(`KP/tier.rs`)。版は命令の中身で決める(`Command::version`。`DeclareOverview` も 4 か 5)。
- 段の門(C# の側): `TierGate` は段 5 の部分を命令ごと落とさず**外して**送る(`CS/Koke.Policy.Host/Version5Parts.cs`)。外しは上の段から順に行い、最後に版を判定し直す(段 5 を外す → 結果が版 4 で接続が版 4 未満なら段 4 の塗りを外す → 接続の版以下のものだけを送る。J-8438)。段 4 の接続では段 4 の塗りが残り、段 3 の接続では両方が落ちる。
- 写し(ADR-032 決定 13 の形のまま): 宣言の写しは、段 5 の物(`drop`、`send_window`)を持つ段があるときだけ頭を段 5 にし、なければ M7 とバイトで同じ。UI の写しは動かない文字の影を残し、段 5 の動きと binding を外して書く(J-8418、J-8452)。
- 段 K は 3 つの機能の振る舞いを作らない: 段 5 の宣言は受けて検べて運ぶが、波(W-T、W-C、W-O)が来るまで kokeWM は描かず再生せず送らない。
  - 注(2026-11-20、CP-M8-2。judgment-log 124 章): 3 つの波が振る舞いを入れた。今の kokeWM は版 5 の接続の文字の影を描き(W-T)、live カーソルを再生して描き(W-C)、概観の `drop` と送りを当てる(W-O)。契約の面と表の案の番号は変えていない。
- 互換の試験(`compatibility.rs`)の J-7932 の直し: `Shapes` が列挙の reserved の範囲と名、メッセージの reserved の名も持ち、凍った段のそれが今のスキーマで外れれば落ちる。凍った段 1–4 の記録と今のスキーマに違いは出なかった(記録は変えていない)。`tier5.binpb` は F で。

## 追記: M8 の段 5(凍結の候補。2026-11-21、M8 の F の作業者 FZ)

m8-plan 5 章の F で、段 5(ADR-031 の文字の影と動くカーソル、ADR-032 決定 15 の概観の送りの契約の面)を凍結の候補にした。凍結の表は `docs/design/m8-stage5-freeze.md`(1–3 章と 6 章。M8-0 で書き、段 K で記述子と照らし、波 W-T、W-C、W-O と F の作業者の注を持つ。頭を「案」から「凍結の候補」にした)。M7 の段 4 の追記と同じく、表をここへ写さず、T1–T3 と T6 はその文書の章を指す(コードの注の「m8-stage5-freeze 1.5」などはそのまま効く)。4 章(wire の見本)と 5 章(凍結と互換の試験)もその文書に残る。決めたところは judgment-log 128.3。**計画 10 章の問い Q1–Q11 に全部答えが出た後の候補**(126 章)で、面を変えうる開いた問いはない。最後の凍結は再関門 R の後。凍結の候補の後に段 5 の面に足すものが見つかったら、足す前にユーザーに聞く。

### T0. この候補で決めたこと

1. **面は今の `PROTO` のまま**(746fcbd1。最後の変更は fcde4944 の W-T の T1)。候補の前に面を足さない。生成したコード(prost と C#)と見本は変えていない。F の前の 2 つの作業(judgment-log 128.1、128.2)も `proto/` に触れていない。
2. **段の範囲**: kokeWM は [2, 5](`KP/session.rs` の `PROTOCOL_VERSIONS`)、出荷するホストは [2, 5](`PolicySession` の Hello (5, 2))。k = 2 のまま(上の追記「M8 の段 5(表の案)」の決定 4 の行の案のとおり)。
3. **削った物も予約もない**: 段 5 の新しいメッセージに予約はない。`CursorLive.mark = 2` と `OverviewSend.window.focused = 10` は足さず、空けておくだけ(ユーザーの答え Q5 と Q7 の (a))。後の段のために取っておいた番号(`Command` と `Event` の 102–199、`UiDeclare` の 3、`OverviewNode` の 6)は使わず予約のまま。`OverviewBody` の 6 も予約のまま(段 4 の A9)。
4. **上限は契約の固定の値**: Welcome の `DeclarationLimits` に足さない(凍結の表 1.6)。文字の影の半径の上限は 64、live カーソルの木は 64 ノード(段 3 の値)。ANGLE の不感帯と持ち上げの距離は S13 の手触りの後に R で凍らせる(凍結の表 7 章の 5)。どれも記述子に入らない。
5. 段 4 の T10 が段 5 へ回したもののうち、A12(概観の窓をワークスペースへ送る)は段 5 の `OverviewSend` で入った。A3 と A8(`UiDeclare` の 3 の overlay の場所)は入れず、後の段へ(M8 の範囲のユーザーの答え。judgment-log 122 章の J-8400)。

- 注(2026-11-24、段 5 の改め。judgment-log 132.1 の J-9039、132.2): 候補の後に、ユーザーの許し(「この2つは段5に足してよいです」)で `UiBinding` に 3 つのフィールド(`chase = 6`、`spin_back = 7`、`spin_back_ms_per_degree = 8`。live の ANGLE の binding の追いと、回りを持った戻り)を足し、候補を作り直した(T7)。1 の「面は今の `PROTO` のまま」はこの改めの前の文。新しいメッセージ、列挙の値、命令、事象、版の範囲は足さない。凍結の表 1.1、1.5、1.6 と 2 章、5 章の注。
- 注(2026-11-27、段 5 の 2 度目の改め。judgment-log 144.1 の J-11504、144.4): 候補の後に、ユーザーの許し(144.1 の J-11504。窓の共有と共有中の窓の見た目の問いの答え)で `UiStateAtom` に `UI_STATE_ATOM_CAPTURED = 14`(窓そのものが共有されている。kokeWM が切り替え、どの窓かをホストに知らせない。作り直しの入力にも insets の場合にもならない)を足し、候補を作り直した(T7)。新しいメッセージ、フィールド、命令、事象、`DeclarationRefusal`、版の範囲は足さない。版の判じは空間と作り直しの入力も読み(Rust の `UiDeclare::version`、C# の `Version5Parts.In`)、門は原子を外さずに宣言を丸ごと落とす。UI の写しは `CAPTURED` を偽に固めて段 3 のまま書く。段 4 の UI の塗りの状態の語は版 1 のまま(`CAPTURED` は入らない)。凍結の表 1.3、1.5 と 2 章、3 章の注。改めた候補のホストと前の候補の kokeWM の組は支えない(一緒に入り一緒に戻る。144.4 の J-11602)。
- 注(2026-12-05、段 5 の 4 度目の改め。judgment-log 147.1 の J-12198、147 章): M8 が `main` に入った(2026-12-02)後に、ユーザーの答え「段 5 に足す (Recommended)」(凍結の表 0 章の「足す前にユーザーに聞く」の問い)で、ホバーの知らせを足し、候補を作り直した(T7)。最初の事象の枝(`Event.pointer_hover = 16`)と最初の新しい列挙(`HoverCause`: MOTION 1、SCENE 2、MOTION_UNFOCUSED 3)で、新しいメッセージ `PointerHover`(`window = 1`、`cause = 2`、`pointer = 3`)。版は 5 のまま(`tier::outgoing` は段 4 以下に送らない。C# の `TierGate.Hears` は段 5 より下で聞かない)。この答えはこの改めについて 2 つの書いた決まりを覆す: 凍結の表 0 章の「M8 のマージで凍結する」(と 1.1 の後の「段 5 で足さないもの」の `Event` の枝)と、決定 7 の「要るものが見つかれば、段を上げて足す」。決定 7 の形は保つ: 事象がポインタを運び(`PointerHover.pointer`)、SDK は事象が運んだ最後のポインタを `World.Pointer` に写す(`WireMapping.PointerOf`)。World のフィールドにしない。安全: 改めの前の C# のホストは知らない種類の事象を落とし(`ToSdk` の `_ => null`、`GenerationalPolicy.Notify` は `[]`。コードで確かめた)、改めの前の段 5 の kokeWM はそれを送らないので、2 度目と 3 度目の改めと違い、混ぜた組はどちらも動く。SDK の API 5 の中の足し: `Event.PointerHover`、`HoverCause`、`FocusFollowsMouseMode`、`PolicyBuilder.OnPointerHover`、`PolicyBuilder.FocusFollowsMouse`(`records-5.txt` は 1 行。`KokeSdkApi(5)` のまま)。前の 3 度の改めは M8 が `main` に入る前のもの。凍結の表の頭、0 章、1.1–1.3、2 章、4 章、5 章、6.2、7 章の 11 の注。
- 注(2026-12-06、段 5 の 5 度目の改め。judgment-log 148.1 の J-12266、J-12268、148 章): M8 が `main` に入った後に、ユーザーの答え「KM1+KM2+KM5 (Recommended)」(その KM2 が、凍結の表 0 章の「足す前にユーザーに聞く」の許し)で、mako の通知のクリックの直しのため `ActivationToken.from_press = 2`(トークンが、それを作ったクライアントの面の上の、その席の最新の押しのシリアルで、30 秒より前でなく作られた: 今クリックした通知やパネル。凍結の表 1.1)を足し、候補を作り直した(T7)。版 1 のメッセージへのフィールドで、新しいメッセージ、列挙、命令、事象、要求、版の範囲は足さない。この答えはこのフィールドについて 2 つの書いた決まりを覆す: 凍結の表 0 章の「M8 のマージで凍結する」と、決定 2 の「その後の足し算は次の段」。決定 7(ポインタ)は当たらない。版は 5 のまま(`tier::outgoing` は段 4 以下で false にする)。混ぜた組はどちらも動く(古いホストは知らないフィールドを飛ばし、古い kokeWM は送らない)。同じ波で、ユーザーの答え「KW1 で直す (Recommended)」が段 3 の T3 の行 1、6、9 と DefaultPolicy の項の意味を線を変えずに改め(T3 の注)、凍った段 3 のメッセージの `PROTO` の注も変えた(下の追記「M8 の普段使い(2026-11-24)」の 3 の「`.proto` の注は凍った記述子のために変えない」から外れる。記述子はソースの情報を持たないので記録は変わらない。judgment-log 148.2 の J-12277)。SDK の API 5 の中の足し: init の性質 `ActivationToken.FromPress`、規則 `Activation.FromFocusedOrClicked`(SDK の既定と DefaultPolicy は `Activation.FromFocused` のまま)、`DecideToplevel` の後の手を許した最小化した窓の戻しにも回す(`records-5.txt` は変わらない。`KokeSdkApi(5)` のまま)。凍結の表の頭、0 章、1.1、2 章、4 章、5 章、6.2、7 章の 12 の注。

### T1. 凍結の表(段 5 で足すもの)

凍結の表 1 章(1.1 契約の入口、1.2 新しいメッセージ、1.3 列挙の値、1.4 live カーソルの木の意味、1.5 検べと断り、1.6 契約の固定の値)。入口: `UiStyle.text_shadows = 36`、`DeclareCursor.live = 7`、`OverviewAction.send_window = 9`、`OverviewInput.on` の `drop = 5`、`WindowChanged.overview = 4`、`UiBinding` の `chase = 6`、`spin_back = 7`、`spin_back_ms_per_degree = 8`(2026-11-24 の改め。J-9039)。新しいメッセージは 4 つ(`UiTextShadows`、`UiTextShadow`、`CursorLive`、`OverviewSend`)。列挙の足し: `UiProperty` の 10、`UiBindTarget` の 11、`UiInputComponent` の 7、`UiStateAtom` の 14(2026-11-27 の 2 度目の改め。judgment-log 144 章)。新しい列挙、命令、事象、要求、`DeclarationKind`、`DeclarationRefusal`、Welcome のフィールドはない。段 4 のメッセージと列挙に段 5 が足したものはこれだけ(`compatibility.rs` の `the_fifth_stage_holds_its_entries`)。 注(2026-12-05、段 5 の 4 度目の改め。judgment-log 147 章): 入口に `Event.pointer_hover = 16`、新しいメッセージ `PointerHover`(5 つ目)、新しい列挙 `HoverCause` を足した。前の文の「新しいメッセージは 4 つ」と「新しい列挙、命令、事象 … はない」はこの改めの前の文。新しい命令、要求、`DeclarationKind`、`DeclarationRefusal`、Welcome のフィールドはまだない。 注(2026-12-06、段 5 の 5 度目の改め。judgment-log 148 章): 入口に `ActivationToken.from_press = 2`(段 1 のメッセージのフィールド)を足した。新しいメッセージと列挙はない。

### T2. 段ごとの送り分け(T2 に段 5 の列を足す)

凍結の表 2 章(段 5 の部分は命令ごと落とさず外して送り、外しは上の段から順に行って最後に版を判定し直す。J-8419、J-8438)。 注(2026-12-05、段 5 の 4 度目の改め): kokeWM からの段 5 の事象 `PointerHover` は段 4 以下に送らない(`tier::outgoing`)。C# の `TierGate.Hears` も段 5 より下で聞かない(1 回 WARN)。 注(2026-12-06、段 5 の 5 度目の改め): 段 4 以下への `Request::Activate` のトークンの `from_press` を `tier::outgoing` が false にする。C# の `TierGate` は変えない。

### T3. 宣言の組と写し

凍結の表 3 章(宣言の写しの頭は段 5 の物を持つ段があるときだけ段 5。UI の写しは動かない文字の影を残し、段 5 の動きと binding を外して書く。ADR-032 決定 13 の形のまま)。

### T6. 互換の行列(T6 に M8 の列を足す)

凍結の表 6 章。6.1 の試験は `compatibility.rs` の `every_host_and_kokewm_talk_at_the_highest_stage_they_share`(M8 の出荷の (5, 2) と段 5 だけの (5, 5))。6.2 の (i)–(vi) は F の e2e(`nested_stages_tier5` の 4 本、`nested_rollback_tier5` の 4 本、前からの `nested_effects_source` の M7 の名の 2 本。judgment-log 128.1、128.2)と L2(`tier5_overview_send` の切り替えの行と、`app::policy::tests::tier5_matrix` の 5 つの始め × 6 つの接続。128.2、128.3)。 注(2026-12-05、段 5 の 4 度目の改め。judgment-log 147.4、147.5): 6.2 に L2 `app::policy::tests::tier5_hover` と `app::input::hover_tests`、C# の `PointerHoverTests` を足した(e2e はない)。 注(2026-12-06、段 5 の 5 度目の改め。judgment-log 148.4、148.5): 6.2 に L2 `app::policy::tests::tier5_activation`(版 4 のセッションに押しを言わない、など)と C# の `ActivationClickTests`、`TaskbarRestoreTests` を足した(e2e はない)。

### T7. 凍った記述子と互換の試験

- `proto/kokewm/policy/v1/frozen/tier5.binpb`(段 5 の凍結の候補。作り方は同じディレクトリの `README.md`: `protoc` 36.1、`--include_imports`、ソースの情報なし)。46,903 バイト、SHA-256 `9db9f58485015dd89fb677e230fea365a7babcbb90941ffa259812dd33738b02`(2026-11-27 に段 5 の 2 度目の改めで作り直した。judgment-log 144.4 の J-11591。前の候補は 2026-11-24 の 46,875 バイト、`6c9f5fb8…b6b0a7` で、差は `UiStateAtom` の値 1 つの足しだけ。その前の 2026-11-24 の作り直しは judgment-log 132.2 の J-9055 で、2026-11-21 の 46,706 バイト、`8fa222de…a581e9` との差は `UiBinding` の 3 つのフィールドの足しだけ)。2 回作って同じバイト。同じ作り方で `tier4.binpb` の元のスキーマ(951a01dc)から作り直すと `tier4.binpb` とバイトまで同じ。`tier1.binpb`–`tier4.binpb` は変えていない。**R の最後の凍結は今のスキーマで作り直して候補とバイトを比べる**。同じなら候補をそのまま、違えば作り直したものを最後の凍結にし、この行を直す。 注(2026-12-02、ユーザーの 3 つの枝の記録。judgment-log 145.7 の J-11366): 候補は 2026-12-01 の段 5 の 3 度目の改め(ユーザーの枝 `sim1222/fix-kokewm-core-review` の 8eb56e68。`m8-cx` では f4b69036。`UiContent.window_app_icon = 6` と `UI_STATE_ATOM_HAS_ICON = 15` の足し)で作り直され、今は 46,998 バイト、SHA-256 `f6a61271d3314175c711b02c8abec4d701823cf625f75be8f1f5a238db19fee7`(上の 46,903 バイト `9db9f584…` は前の候補。枝の `frozen/README.md` によれば、差はフィールド 1 つと列挙の値 1 つの足しだけ)。`tier1.binpb`–`tier4.binpb` は変わらない。R の最後の凍結はこの候補と比べる。 注(2026-12-05、段 5 の 4 度目の改め。judgment-log 147.3 の J-12230): 候補を作り直した。今は 47,371 バイト、SHA-256 `023f26358a9c093a98a75cbb926924548a1f02759796ad4db2a415f7f2cc07b1`(前の候補は上の 46,998 バイト `f6a61271…19fee7`。`protoc --decode` の差は足しだけ: 足した行 55、消えた行 0、1 つのファイル、`SourceCodeInfo` なし)。2 回作って同じバイト。作り方の確かめに `tier4.binpb` を 951a01dc の `policy.proto` から、釣り合いの確かめに前の候補を 43281455 の `policy.proto` から作り、どちらもバイトまで同じ。作ったのは `target/m8/cx/tools/run.sh` の下(`capped.sh --mem 16G`)。`tier1.binpb`–`tier4.binpb` は変わらない(SHA-256 が前と同じ)。R の最後の凍結はこの候補と比べる。 注(2026-12-06、段 5 の 5 度目の改め。judgment-log 148.3 の J-12302): 候補を作り直した。今は 47,402 バイト、SHA-256 `19d5d9b02f45863898ab1b07c81566b22ff592a01474af2c4ce4b844dcf11c35`(前の候補は上の 47,371 バイト `023f2635…cc07b1`。`protoc --decode` の差は足しだけ: 足した行 7、消えた行 0、1 つのファイル、`SourceCodeInfo` なし)。2 回作って同じバイト。作り方の確かめに `tier4.binpb` を 951a01dc の `policy.proto` から、釣り合いの確かめに前の候補を f55ad6f0 の `policy.proto` から作り、どちらもバイトまで同じ。作ったのは `target/m8/cx/tools/run.sh` の下(`capped.sh --mem 16G`)。`tier1.binpb`–`tier4.binpb` は変わらない(SHA-256 が前と同じ)。R の最後の凍結はこの候補と比べる。
- `crates/koke-policy/tests/compatibility.rs`: 凍った段 1–6 の全部が今のスキーマに同じ形であること(`the_frozen_stages_are_in_the_schema_unchanged`)、段 5 の記録が段 4 の記録を全部持ち、後の段のために取っておいた番号が予約のままなこと(`the_fifth_stage_keeps_the_fourth`)、凍結の表の段 5 の入口と値と 4 つの新しいメッセージがどれも段 5 の記録にあり、段 4 のメッセージと列挙に足したものは表のものだけ(`the_fifth_stage_holds_its_entries`。今のスキーマの検査は段 6 の追記を参照)、段 5 の写しのスキーマで壊す変更が段 5 の記録だけで落ちること(`send_window` を消す、`UI_INPUT_COMPONENT_ANGLE` の番号替え、`follow` を oneof に、`CursorLive.buttons` の型替え、`DeclareCursor.live` の名替え、`UiBinding.spin_back_ms_per_degree` の型替え。`OverviewSend` に足すのは通る)、互換の行列(T6)。 注(2026-12-05、段 5 の 4 度目の改め): 今は 5 つの新しいメッセージ(`PointerHover`)と新しい列挙 `HoverCause`(`STAGE5_ENUMS`。新しい列挙はこれだけで、どれも表の値だけを持つ)。段 5 の壊す変更に 2 つ足した: `Event.pointer_hover` を消す、`HOVER_CAUSE_MOTION_UNFOCUSED` の番号替え(どちらも段 5 の記録だけが落とす)。 注(2026-12-06、段 5 の 5 度目の改め): `STAGE5_FIELDS` に `ActivationToken` の 2。段 5 の壊す変更に `from_press` の型替え(bool → uint32。段 5 の記録だけが落とす)を足した。
- C# の `Tier5FixtureTests` と Rust の `tier5_fixtures.rs` が段 5 の wire の見本(凍結の表 4 章の 5 つ)を同じに読む。 注(2026-11-24、段 5 の改め。judgment-log 132.4 の J-9054): 今は 7 つ(F の 6 つ目 `unknown-enum-from-policy-tier5` と、改めの `cursor-turning`: `chase` と `spin_back` を持つ live の角、`chase` だけで版 5 になる休みのカーソル、その 2 つの段 4 の `NotInVersion`)。

### T8. ADR-022 の決定の確定(M8 の完了で)

- 決定 4: 範囲の行は kokeWM [2, 5]、ホスト [2, 5](T0 の 2)。
- 決定 12(UI の木): 段 5 も overlay の場所と UI の命令と事象を足さない。`UiDeclare` の 3 と `Command`、`Event` の 102–199 は予約のまま(T0 の 3、5)。 注(2026-12-05、段 5 の 4 度目の改め): `Event.pointer_hover` は 16(100 より下)で UI の事象ではない。`Command`、`Event` の 102–199 は予約のまま。
- 決定 17 の段 5 の分: 上限は契約の固定の値(凍結の表 1.6)。断りは段 4 までの種類と理由で言う(凍結の表 1.5)。
- 確定は M8 の完了(最後の凍結は再関門 R の後)。

### T9. 凍結の候補で開いたままのもの

- 凍結の表 7 章の 5: ANGLE の不感帯と持ち上げの距離(S13 の後、R で凍らせる)。記述子に入らない。
- 凍結の表 4 章の 6 つ目の見本 `unknown-enum-to-policy-tier5`(F のもの。まだない)。記述子に入らない(judgment-log 128.3 の J-8872)。 注(2026-11-21、judgment-log 128.6): `unknown-enum-from-policy-tier5`(from_policy)として作った。T9 に残るのは 7 章の 5 と C1。
- judgment-log 付録 A の GPLv3 §7 の例外の問い(C1)は、M7 の T10 の「記録だけ」のまま。候補のバイトも振る舞いも変えない。 (2026-12-10)MIT にした: ADR-001 の 2026-12-10 の追記、judgment-log J-12537、J-12547(段 5 の候補の記述子はバイトまで同じ)。 (2026-12-12)C1 の答えは MIT で、§7 の例外ではなかった。§7 の追加の許可は別の問い(judgment-log J-12553)で、ユーザーが 2026-12-10 に付けると答え、`LICENSES/kokeWM-policy-exception.txt` に書いた(ADR-001 の 2026-12-10 の追記の 5、judgment-log 151 章の CP3 の段 UL)。

## 追記: M8 の普段使い(2026-11-24。全画面に入る時とデコレーションの最大化ボタンの遷移)

ユーザーの頼み(judgment-log 129 章の J-8932)で kokeWM の振る舞いを 2 つ広げた。契約(`PROTO`、凍った記述子、段)と 7.3 の表の列は変えない。

1. **デコレーションの最大化ボタン**(J-8934): kokeWM のデコレーション(ポリシーの木、既定のパッケージの木、非常の枠)の最大化と戻しのボタンは、7.3 の「大きさの状態(クライアントの最大化と fullscreen)」の行と同じく trigger STATE の規則で選ぶ(規則がなければ即時。前は選びがなく即時)。最小化のボタンは前から「最小化(クライアント)」の行(MINIMIZE の規則、なければ config.toml の `minimize`)。
2. **全画面に入る変化**(J-8933): どの列の選び(クライアントとタスクバーの求めの STATE の規則、ポリシーの `SetState.transition`)でも、crossfade を選んでいれば全画面の覆いへ cross-fade する(前は覆いへの置き場は種を取らず即時。ADR-027 の POL の追記の 5)。選びがなければ即時のまま。選びが宣言した STATE の効果(ユーザーの効果か、既定のパッケージが組み込みの代わりに立てた効果)なら、それも同じ種と始まりで覆いへ動く(m7-plan 4.4 の E4。`app::windows::crossfade`。2026-11-24 の見直しで足した: judgment-log 129.4 の J-8959)。
3. **SDK**(J-8935): `Changes.ToggleState(id, state, transition)`。wire は `SetState.transition` のまま。SDK と koke-policy の `AnimationTrigger.State` の文書に、タスクバーの求めと 1 のボタンも書いた(`.proto` の注は凍った記述子のために変えない)。

## 追記: M8 の普段使い(2026-12-06。起動とフォーカス)

ユーザーの頼み(judgment-log 148 章の J-12261: waybar で最小化した窓を戻した時と、mako で通知をクリックした時に、窓にフォーカスが当たらない)の調べと、ユーザーの 3 つの答え(148.1 の J-12266–J-12268)で、契約の意味を改め、段 5 の凍結の候補にフィールドを 1 つ足した。この ADR の決定は変えない。

1. **KW1**(J-12266、J-12271–J-12276): 許したタスクバーの最小化した窓の戻し(`ToplevelAction.set_minimized` が false)は、答えを当てる時に窓が map されていれば activate として仕上げる(戻し、ポリシーの隠しを解き、窓のワークスペースを見せ、前に出してフォーカス。打鍵の待ちなし)。map されていない窓は戻すだけ。lock の間は行 9 のとおり解除まで待ち、解除の時に待った動作で決め直す。同じ窓と種類の新しい求めは、解除を待つ戻しも取り消す(行 6)。線は変えず、版 3 からのどの版にも当たる。T3 の行 1、6、9 と DefaultPolicy の項、凍結の表(m6-stage3-freeze 3 章)の同じ所に注。見せていないワークスペースの窓はそのワークスペースへ切り替える(ユーザーの答え「そのワークスペースへ切り替える (Recommended)」、J-12267。SDK の `BuiltPolicy` は戻しにも `ActivateGroup` を along に入れ、kokeWM の `ShowGroupOf` は手で書いたポリシーと FloatingPolicy のため)。
2. **`.proto` の注**(J-12277): 凍った段 3 のメッセージ(`ToplevelAction.set_minimized`、`ToplevelRequest`)の注に 1 の意味を書いた。上の追記「M8 の普段使い(2026-11-24)」の 3 の「`.proto` の注は凍った記述子のために変えない」(J-8935。生成したコードをバイトで変えないため)から外れる。同じ変更で `from_press` のために二つの線(prost と C#)を作り直し、記述子はソースの情報を持たないので凍った記録は注で変わらない。この後、メッセージ、フィールド、列挙の注を変えたら二つの作り直しをやり直す(`generated` の試験と `check-cs.sh` の 1 段目が漏れを捕まえる)。
3. **KM2**(J-12268、J-12280–J-12285): 段 5 の凍結の候補の 5 度目の改め `ActivationToken.from_press = 2`(上の追記「M8 の段 5(凍結の候補)」の T0 の注)。SDK は init の性質 `ActivationToken.FromPress` と選べる規則 `Activation.FromFocusedOrClicked`(既定は `Activation.FromFocused` のまま。FloatingPolicy も)。
4. **KM1 と KM5**(ADR-018 の追記「M8 の普段使い(2026-12-06。起動とフォーカス)」、ADR-002 の追記「M8 の普段使いの Smithay の patch 20–21」): トークンは求めた面より長く生き、何もしない活性は INFO の行に出る。契約の面は変えない。

## 参照

- [M3-0 と M3 の実装計画](../design/m3-plan.md)(1.1 の「ポリシーの契約」と「C# のホスト」、3 の 20–29、3 の 33、3 の 39、3 の 44、3 の 49、3 の 50、4.5、5 章の Z7、Z7b、H1 と「M2 の Codex の見直しから」の Z7 と H1、11 章、13.1、13.4、14 章の A2、A6、A17、F13 と「採らなかったもの」)
- [M2 実装計画](../design/m2-plan.md)(3 の 17、15.11、15.12)
- [M2 の Codex の見直しの記録](../design/m2-codex-review.md)(B6-03、B9-01、B9-02、10 章の B9-UD1 と B6-UD3)
- [設計書 §0、§6.2、§6.3、§6.11](../design/architecture-proposal.md)
- [契約 v2 の `.proto` の案](../design/policy-v2-proto-sketch.md)(同じ波。フィールド番号、段、上限の案)
- コード: `PROTO`、`KP/`(`session.rs`、`contract.rs`、`check.rs`、`floating.rs`、`wire/convert.rs`、`wire/frame.rs`)、`KC/app/policy.rs`、`KC/app/policy/`(`remote.rs`、`remote/channel.rs`、`bindings.rs`、`failover.rs`、`bridge.rs`)、`KC/app/activation.rs`、`KC/app/services.rs`、`KC/app/supervisor.rs`、`KC/app/arrange.rs`、`KC/wm/snap.rs`、`KC/app/interactive/snap.rs`、`CS/Koke.Policy.Host/`(`PolicySession.cs`、`PolicyHost.cs`)、`CS/Koke.Policy.Sdk/`(`IPolicy.cs`、`PolicyBuilder.cs`、`KeyBindings.cs`、`Workspaces.cs`、`WorldQueries.cs`)、`CS/Koke.Policy.Default/DefaultPolicy.cs`、`scripts/check.sh`、`CS/Directory.Build.props`
- ADR-005(台帳)、ADR-006(時間。M3-0)、ADR-007(契約の区分。追記 M2)、ADR-009(カーソル。追記 M2)、ADR-017(バインドの層と保留)、ADR-018(ポリシーの契約)、ADR-020(監督)、ADR-023(C# のソースとホットリロード。M3)

## 追記(2026-12-17) 段 6 のカーソル移動

kokeWM とホストの版の範囲は [2, 6]、SDK API は 6。段 1–5 の記述子を変えず、段 6 で `Command.kind` に `Point warp_cursor = 25` だけを足す。段 5 以下の相手に未知の oneof を送ると、同じ束のほかの命令や答えも失いうる。ホストは交渉した版でこの命令だけを外して一度警告する。段 6 の記述子と両言語で読む見本は `frozen/tier6.binpb` と `testdata/tier6/warp-cursor.frames`。

`compatibility.rs` の `the_frozen_stages_are_in_the_schema_unchanged` は段 1–6 を調べる。今のスキーマと凍結の表を比べる検査は、段 5 の `the_fifth_stage_s_entries_are_the_freeze_table_s` から `stage_six_adds_only_its_commands_and_tiled_edges_to_stage_five`(前の名は `stage_six_adds_only_warp_cursor_to_stage_five`)に移した。段 6 の記述子と今のスキーマのどちらも、段 5 の記録に下の項の分だけを足した形であることを確かめる。

座標は `OutputInfo.rect` と同じ大域の論理ピクセル。NaN と無限大を含む命令は個別に断る。束の最後の有効な点を現在の出力の和集合に収める。右端と下端は含めない。出力がない、ポインタが外にある、移動先が同じ、セッションがロック中、ボタン押下や窓の移動・大きさ変え、popup やドラッグなどの掴み、概観や画面の選択、クライアントの有効な lock または confine の間は何もしない。後で再生しない。移動の前に、同じ束でほかの出力にキーボードのフォーカスが移ったときも、フォーカスを失った窓の制約を解除する。

移動はポインタのフォーカスを更新する。キーボードのフォーカス、相対移動、アイドル時間は変えない。下の窓の変化は束の最後に `PointerHover` の `SCENE` として知らせる。成否の返答はなく、SDK の `Changes.World.Pointer` は観測した位置のまま保つ。

## 追記(2026-12-17) 段 6 のタイルの辺

Sway のようなタイルのポリシーが、窓のクライアントに xdg-shell の `tiled_*` を伝えられるようにした(GTK、Qt、Electron などが影と角の丸みを外し、与えた大きさをそのまま取る)。段 6 はまだ凍結していないので、同じ段 6 に足す(段 7 は作らない。judgment-log の J-12824)。段 6 は段 5 の記録に、`Command.kind` の `Point warp_cursor = 25` と `SetTiled set_tiled = 26`、`ManageReply` の `TiledEdges tiled = 9`、メッセージ `SetTiled { PolicyWindowId id = 1; TiledEdges edges = 2; }` と `TiledEdges { bool top = 1; bool bottom = 2; bool left = 3; bool right = 4; }` だけを足す。`TiledEdges` は `ResizeEdges` と同じ形。辺がないことは、フィールドがないことでも、全部 false の `TiledEdges` でもよい(送るときはどちらの言語も外す)。両言語で読む見本は `testdata/tier6/set-tiled.frames`(辺のある `SetTiled` と辺のない `SetTiled`)。

- 段 5 以下の相手: ホストの `TierGate` が `SetTiled` を外し、`ManageReply.tiled` を外して残りの答えを送る(それぞれ一度警告)。古いホストから届いても、kokeWM は `SetTiled` を版で断り、`ManageReply.tiled` を外して(`within_version`、一度警告)残りを当てる。
- 窓の辺は窓ごとに kokeWM が持ち、ポリシーが別の辺を言うまで変わらない(窓のタグと同じく、ポリシーの再起動、ホットリロード、FloatingPolicy への手渡しとクライアントの unmap をまたぐ)。`World` には出さない。SDK の `Changes.SetTiled` は世界にある窓には毎回送り、kokeWM はクライアントに伝える辺が変わらないとき configure を送らない。
- クライアントに伝える辺(`app::arrange` の `retile`): 最大化と全画面の間はなし。移動の落としでスナップした間はスナップの辺(`SetTiled` はスナップを終えず、辺を覚えるだけ。スナップの辺は窓ごとに覚え、クライアントの unmap と map の後の configure も伝える)。それ以外はポリシーの辺。最大化、全画面、スナップが終わると、その終わりの configure でポリシーの辺を伝える。ポリシーの `Place` と `SetState` は前のとおりスナップを終え、ほかに configure を送らない形(大きさの同じ移動、`SetState(Normal)` だけ)でも束の終わりにポリシーの辺を送る。ユーザーの移動と大きさ変えはポリシーの辺を変えない(ポリシーは `InteractiveStarted` を見て自分で変える)。
- 束の中: `SetTiled` は束のほかの操作より先に辺を覚える(クライアントの次の configure の中身しか変えないので、ポリシーからは順の違いが見えない)。辺を configure の状態に載せるのは configure を送る所だけ: 同じ窓の `Place` の configure、大きさの状態の configure、なければ束の終わりの辺だけの configure 1 つ。`SetTiled` と `Place` の順によらず configure は 1 つ。束の最大化が取り消す対話の大きさ変えの終わりの configure は、途中の辺を伝えない(2026-12-17、Codex の見直しの S2)。
- 辺と装飾の内側(2026-12-17、Codex の見直しの M1): 装飾の内側の幅(insets)が辺で変わるとき(`Snapped*` の状態で縁を外す装飾)、configure はそれが伝える辺の insets の内側の大きさを求める。辺だけが変わる configure と、今の枠と同じ大きさの `Place` は、求めていた枠(クライアントが大きさを選んだ窓は、待つ `Place` か見えている枠)を新しい insets の内側で求め直し(同じ大きさの `Place` もその configure を待つ)、新しい窓の最初の configure は答えの大きさから辺の insets を引く。insets の変わらない辺の変わりは大きさを変えず、束はその configure を待たない。前の束がまだ待つ窓への `Place` は、枠が同じでも自分の configure を待つので、前の束の置き場が後の `Place` を上書きしない(2026-12-17、Codex の 2 回目の見直しの M1。J-12835)。さらに新しい置き場は、待つ束(ほかの窓も待つ束を含む)と同じ束が持つその窓の置き場を外すので、ほかの窓を待って後で当たる古い束も窓を戻さない(Codex の 3 回目の見直しの M1。J-12836)。外された置き場と一緒に終わるもの(その窓の落としの到着、ワークスペースへの加わり、動かしの終わりの知らせ)は新しい置き場の束へ移り、加わるかどうかは、束が当たるときに、落としを外した最も新しい置き場が落としの出力の上にあるかで決まる(Codex の 5 回目の見直しの M1。J-12838)。同じ束で前の操作がもう大きさを求めた窓の `Place` は、枠が同じでも自分の大きさを求め直す(Codex の 4 回目の見直しの M1〜M3。J-12837)。
- 新しい窓: `ManageReply.tiled` は最初の configure に、答えの大きさと状態と一緒に乗る(最大化か全画面で始まる窓には伝えず、そこから出たときに伝える)。窓は地図に載るまで世界にないので、`Answer.along` の `SetTiled` は前のとおり断られる。
- kokeWM が描く装飾の状態 `SNAPPED_LEFT` などは、クライアントに伝える辺をそのまま映す。ポリシーが辺を言った窓も、スナップした窓と同じ見た目の状態になる。
