<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# 契約 v2 の段 5: 凍結の表、段ごとの送り分け、wire の見本の一覧(凍結の候補)

m8-plan(第 3 版)の 3 章と 4 章を、段 5 の凍結の候補(F)の前に決めておく表に落とした案。M7 の `docs/design/m7-stage4-freeze.md`(段 4 の凍結の表)と同じ形で、凍結の候補で ADR-022 の追記がこの文書を指す。

- 作成: 2026-11-19(M8-0。枝 `m8`(9764574a から)の作業木 `target/wt-m8-0`。文書だけで、生成も試験もしていない)。判断は judgment-log 122 章(計画の選び 122.3 の J-8401–J-8426、Codex の計画の見直しの当て 122.4 の J-8427–J-8447、抜けの確かめの当て 122.5 の J-8448–J-8453)。2026-11-19 に Codex の計画の見直し(CXP1、CXP2)を当てた: 段の外しの順(2 章)、live の木の CLICK と ANGLE(1.4)、`drop` の源(1.1、1.5)、知らせの条件(1.1、1.2)、行列の (iii) と e2e(6.2)。 同じ日に抜けの確かめ(critic)を当てた: 送りの焦点、遷移、家族(1.2)、live の木の表に留める試験の列と根の大きさ、隠したカーソル(1.4)、断りの表(1.5)、定数の試験(1.6)、UI の写し(3 章)、行列の (iv) と登録(6.2)、開いた点(7 章)。
- 状態: **案**。段 K の持ち手が `protoc` 36.1 の記述子で番号、名、型、oneof の所属、`optional`、`reserved` を 1 つずつ照らして確定する(M7 の E1K と同じ)。値、上限、定数は推論か案で、P0 が測ったものだけ「測った」と書く。頭の状態は「案」→「凍結の候補」(F)→「凍結」(R の後のユーザーの答えの後)。
- 状態(2026-11-20、段 K の統合。judgment-log 123 章): **案**のまま、**段 K で照らした**。段 K の確かめ手 CP-M8-1 が、HEAD(8b31b67a。m7 のマージの準備の取り込みの後)と段 K の作業木の `PROTO` から `protoc` 36.1(`--include_imports`)で記述子を作って比べた: HEAD の記述子は凍った `tier4.binpb` とバイトで同じで、差は足しだけ(消した行 0)、どの足しも 1.1–1.3 の番号、名、型、oneof の所属、`optional` のとおりで、表にない足しも新しい `reserved` もない(123.5 の J-8509)。表の行はどれも段 K のコードと同じ(下の K1、K2 の注、1.6 と 7 章の注)。P0 の CPU の 2 つ(P0-T、P0-C1)の数を 1.2、1.6、7 章に「測った」として書いた(`docs/research/evidence/m8-p0/`)。値の変わる所(文字の影の半径の上限 64、live の木のノードの上限)は波が作って候補の前にこの表を直す。凍結の候補は F。
- 状態(2026-11-20、ユーザーの答え。judgment-log 126 章): **案**のまま。計画 10 章の Q1–Q11 にユーザーが答え(全部勧め: Q1 (a)、Q2 (a)、Q3 (c)、Q4–Q11 (a))、7 章の 2、3、4、8 を閉じた。表の番号、名、型、意味は変わらない(`CursorLive.mark = 2` と `OverviewSend.window.focused = 10` は足さず、空けておくだけ)。1.2 の送りの当て方に置き場の 1 文を書いた。
- 状態(2026-11-21、F の作業者 FZ。judgment-log 128.3): **凍結の候補**(前は案)。今の `PROTO`(746fcbd1。最後の変更は fcde4944 の W-T の T1)から `proto/kokewm/policy/v1/frozen/tier5.binpb` を作った(46,706 バイト、SHA-256 `8fa222de73ddf50d82c893198db0bb60ba68bf72f6703174f614113ac1a581e9`。作り方は `frozen/README.md`)。F の前の 2 つの作業(128.1、128.2)は `proto/` に触れていないので、候補は段 K と波の後のスキーマそのもの。計画 10 章の問いに全部答えが出た後の候補で(126 章)、面か記述子を変えうる開いた問いはない。開いたままの 7 章の 5(ANGLE の不感帯と持ち上げの距離)は契約の固定の値で、記述子に入らない。R の最後の凍結は今のスキーマで作り直して候補とバイトを比べる(M7 の段 4 の形)。表の行の意味はこの候補で変えていない: 5 章、6.2、7 章に注を足しただけ。4 章の 6 つ目の見本 `unknown-enum-to-policy-tier5` はまだない(記述子に入らない。J-8872)。 注(2026-11-21、F の見直しの直し。judgment-log 128.6): その見本は `unknown-enum-from-policy-tier5`(from_policy)として作った(4 章の注)。候補のバイトは変わらない。ADR-022 の追記「M8 の段 5(凍結の候補)」がこの文書を指す。 注(2026-11-24、段 5 の改め): 候補は作り直した(次の行)。
- 状態(2026-11-24、段 5 の改め。judgment-log 132 章): **凍結の候補**のまま、候補を改めた。0 章の「凍結の候補の後に段 5 の面に足すものは、足す前にユーザーに聞く」のとおりユーザーに聞き、ユーザーが「この2つは段5に足してよいです」と答えた(J-9039)ので、live の ANGLE の binding の追いと、回りを持った戻りを `UiBinding` の 3 つのフィールド(`chase = 6`、`spin_back = 7`、`spin_back_ms_per_degree = 8`)として足した(1.1、1.4 の後の注、1.5、1.6、2 章と 5 章の注)。`tier5.binpb` を作り直した(46,875 バイト、SHA-256 `6c9f5fb8c8c00571cc806dfee07f24403f29e8bc90e586ebd167cd0af9b6b0a7`。作り方は `frozen/README.md` のまま。前の候補 46,706 バイト `8fa222de…a581e9` との差は 3 つのフィールドの足しだけ。J-9055)。新しいメッセージ(4 つのまま)、列挙の値、命令、版の範囲は変えていない。最後の凍結は R とユーザーの答えの後のまま。R は今のこの候補と比べる。 注(2026-11-27、段 5 の 2 度目の改め): 候補はまた作り直した(次の行)。
- 状態(2026-11-27、段 5 の 2 度目の改め。judgment-log 144 章): **凍結の候補**のまま、候補を改めた。0 章のとおりユーザーに聞き、ユーザーが `UI_STATE_ATOM_CAPTURED = 14` を段 5 に足してよいと答えた(144.1 の J-11504。問いは窓の共有のデコレーションと、共有中の窓のポリシーの見た目: 144 章の頭)ので、`UiStateAtom` に `CAPTURED = 14`(窓そのものが共有されている。kokeWM が切り替え、どの窓かをホストに知らせない)を足した(1.3、1.5、2 章と 3 章の注)。`tier5.binpb` を作り直した(46,903 バイト、SHA-256 `9db9f58485015dd89fb677e230fea365a7babcbb90941ffa259812dd33738b02`。作り方は `frozen/README.md` のまま。前の候補 46,875 バイト `6c9f5fb8…b0a7` との差はその値の足しだけ。144.4 の J-11591)。新しいメッセージ、フィールド、命令、事象、`DeclarationRefusal`、版の範囲は足していない。ユーザーの許しは値の足しのためのもので、それに伴う読みの決め(版の判じ、UI の写し、UI の塗りの状態の語、SDK の先の評価)はこの回の決め(出どころ A。144.4)で、下の 1.3、1.5、2 章、3 章の行と注に書いた。最後の凍結は R とユーザーの答えの後のまま。R は今のこの候補と比べる。
- 2026-12-01 の段 5 の 3 度目の改めで、**凍結の候補**に `UiContent.kind` の `Empty window_app_icon = 6` と `UI_STATE_ATOM_HAS_ICON = 15` を足した。`frozen/README.md` の手順で `tier5.binpb` を作り直した。46,998 バイト、SHA-256 `f6a61271d3314175c711b02c8abec4d701823cf625f75be8f1f5a238db19fee7`。前の候補との差はフィールドと列挙値が 1 つずつ。最後の凍結は R とユーザーの答えの後。 注(2026-12-02、ユーザーの 3 つの枝の記録。judgment-log 145.7 の J-11366): この改めはユーザーの枝 `sim1222/fix-kokewm-core-review`(8eb56e68。`m8-cx` では f4b69036)の変更で、0 章の「足す前にユーザーに聞く」は、足したのがユーザー自身なので満たす。足し算だけで、`tier1.binpb`–`tier4.binpb` は変わらない。`tier5.binpb` は枝のバイトのまま(作り直していない)。 注(2026-12-05、段 5 の 4 度目の改め): 候補はまた作り直した(次の行)。
- 状態(2026-12-05、段 5 の 4 度目の改め。judgment-log 147 章): **凍結の候補**のまま、候補を改めた。M8 が `main` に入った(2026-12-02 の早送り)後の最初の段 5 の面の変更で、事象(`Event`)の枝を足す最初の改め。0 章の「凍結の候補の後に段 5 の面に足すものが見つかったら、足す前にユーザーに聞く」のとおりユーザーに聞き、ユーザーが「段 5 に足す (Recommended)」と答えた(147.1 の J-12198)。この答えはこの改めについて 2 つの書いた決まりを覆す: 0 章の「M8 のマージで凍結する」(と 1.1 の後の「段 5 で足さないもの」の `Event` の枝)と、ADR-022 決定 7 の「要るものが見つかれば、段を上げて足す」。足したもの: `Event.pointer_hover = 16`、新しいメッセージ `PointerHover`(`window = 1`、`cause = 2`、`pointer = 3`)、新しい列挙 `HoverCause`(UNSPECIFIED 0、MOTION 1、SCENE 2、MOTION_UNFOCUSED 3)(1.1、1.2、1.3、2 章、4 章、5 章、6.2、7 章の 11)。`frozen/README.md` の手順で `tier5.binpb` を作り直した: 47,371 バイト、SHA-256 `023f26358a9c093a98a75cbb926924548a1f02759796ad4db2a415f7f2cc07b1`。前の候補は 46,998 バイト `f6a61271…19fee7` で、`protoc --decode` の文の差は足しだけ(足した行 55、消えた行 0。147.3 の J-12230)。版は 5 のまま(kokeWM [2, 5]、出荷のホスト [2, 5]、SDK の API 5)。2 度目と 3 度目の改め(「その組は支えない」)と違い、混ぜた組はどちらも動く: 改めの前の C# のホストは知らない種類の事象を落とし(`WireMapping.ToSdk` の `_ => null`、`GenerationalPolicy.Notify` は `[]`)、改めの前の段 5 の kokeWM はそれを送らない。前の 3 度の改めは M8 が `main` に入る前のもの。最後の凍結は R とユーザーの答えの後のまま。R は今のこの候補と比べる。
- 状態(2026-12-06、段 5 の 5 度目の改め。judgment-log 148 章): **凍結の候補**のまま、候補を改めた。mako の通知のクリックで窓にフォーカスが当たらない件の直しで、契約の事実 `ActivationToken.from_press = 2`(版 1 のメッセージへのフィールド。トークンが今クリックした通知やパネルの押しで作られたか)を足した。0 章の「凍結の候補の後に段 5 の面に足すものが見つかったら、足す前にユーザーに聞く」のとおりユーザーに聞き、ユーザーが「KM1+KM2+KM5 (Recommended)」と答えた(その KM2 が足す許し。148.1 の J-12268)。この答えはこのフィールドについて 2 つの書いた決まりを覆す: 0 章の「M8 のマージで凍結する」と、ADR-022 決定 2 の「その後の足し算は次の段」(148.2 の J-12291)。1.1 の後の「段 5 で足さないもの」は枝と値を挙げ、フィールドを挙げないので当たらない。`frozen/README.md` の手順で `tier5.binpb` を作り直した: 47,402 バイト、SHA-256 `19d5d9b02f45863898ab1b07c81566b22ff592a01474af2c4ce4b844dcf11c35`。前の候補は 47,371 バイト `023f2635…cc07b1` で、`protoc --decode` の文の差は足しだけ(足した行 7、消えた行 0。148.3 の J-12302)。版は 5 のまま(kokeWM [2, 5]、出荷のホスト [2, 5]、SDK の API 5)。混ぜた組はどちらも動く: 改めの前の C# のホストは知らないフィールドを飛ばし(`FromFocused` だけを読む)、改めの前の kokeWM はそれを送らない(SDK の規則は false を見て `FromFocused` と同じになる)。同じ波の KW1(タスクバーの許した戻しを activate として仕上げる。ユーザーの答え「KW1 で直す (Recommended)」、148.1 の J-12266)は、段 3 の `Request::Toplevel` の表の行 1、6、9 の意味を線を変えずに改める(0 章の注、m6-stage3-freeze 3 章の注)。最後の凍結は R とユーザーの答えの後のまま。R は今のこの候補と比べる(1.1、2 章、4 章、5 章、6.2、7 章の 12)。
- 注(2026-11-20、段 K の作業者 K1。判断は judgment-log 123.3 の J-8471–J-8496): 1.1–1.3 の番号、名、型、oneof の所属、`optional` を `PROTO` に足し、`protoc` 36.1 の記述子で照らした(`compatibility.rs` の `the_fifth_stage_s_entries_are_the_freeze_table_s` が表の全部を名指し、段 4 の記録に足したものが表のものだけで、新しいメッセージが 4 つだけ、新しい列挙がないことを見る)。番号と名は表のまま。コードが表と違った所(どれもコードの方に合わせて表を直した): `to_direction` の UNSPECIFIED は wire の誤り(1.2、1.5)、送りの組の検べはどれも `KP/overview.rs`(1.5)、ドラッグの放しの送りを断る(1.2、1.5)、`to_number` の上限は `MAX_ITEMS`(1.2)、効果の binding の ANGLE は `INVALID`(1.5)。段 K は 3 つの機能の振る舞いを作らない: 段 5 の宣言は受けて検べて運ぶが、波(W-T、W-C、W-O)が来るまで描かず再生せず送らない(1.5 の後の注)。
- 注(2026-11-20、段 K の作業者 K2。判断は judgment-log 123.4 の J-8497–J-8508): C# の側を作った。`CS/Koke.Policy.Wire/Generated/Policy.g.cs` を `protoc` 36.1 で作り直し(`check-cs.sh` の作り方のまま)、段 5 の部分の読みと外しを `CS/Koke.Policy.Host/Version5Parts.cs`(`In`、`Without`)に、外しの順と判定し直しを `TierGate` に入れ(2 章の後の注)、出荷のホストを [2, 5]、SDK の API を 5 にした(`KokeSdkApi(5)`、`SdkApi/records-5.txt`、skel の `sdk_api = 5`)。SDK の列挙は契約の値を全部名指す(`UiWireTests`)ので、段 5 の 3 つの値の名だけを足した(`UiProperty.TextShadows`、`UiBindTarget.TextShadowMix`、`UiInputComponent.Angle`。それを使う API と SDK の検べ(ANGLE は live のカーソルの木だけ)は波)。C# の `Tier5FixtureTests` が 4 章の 5 つを読み、`KOKE_REGEN=1` で作った `.frames` は K1 のバイトと同じだった。表と違った所: 1.3 の `UiProperty` の行の「`SetMotion` を含む」(`UiSetMotion` の `UiMotion` は性質の列挙を持たないので、`SetMotion` は版 3 のまま。Rust の `UiPatch::version` も同じ。表を直した)。出荷のホストが段 5 で迎えられるので、制限のないホストの Hello を待つ e2e の期待(`crates/kokewm/tests/e2e/nested_policy.rs` の 3 つ、`nested_effects_source.rs` の 8 つ)と `app::policy::remote::tests` の `the_csharp_default_host_serves_a_session` を版 5 にした(e2e は GPU を使わないこの段では回していない。F の full で確かめる。段 4 に絞ったホストの行はそのまま)。
- 9764574a で照らしたこと: `PROTO` の空き(`UiStyle` は 1–14、21–25、30–35、40–47 で 20 と 24 が予約、`UiProperty` は 1–9、`UiBindTarget` は 1–10、`UiInputComponent` は 1–6、`DeclareCursor` は 1–6、`OverviewAction.kind` は 1–8、`OverviewInput.on` は 1–3 で `action = 4` は oneof の外、`WindowChanged` は 1–3)、`frozen/tier4.binpb`(45,579 バイト、SHA-256 `3a8ca510…12f7b`)、`KP/session.rs`(`PROTOCOL_VERSIONS` = [2, 4])、`CS/Koke.Policy.Host/PolicySession.cs`(`ProtocolVersion = 4, MinProtocolVersion = 2`)、`CS/Koke.Policy.Host/TierGate.cs`(`WithoutVersion4` は段 4 の塗りを外して送る)、`crates/koke-policy/tests/compatibility.rs`(`KEPT_FOR_LATER`、J-7932)、ADR-022 の T10。
- 言葉(J-8210): 契約の `Group`(ワークスペース)。文ではワークスペースと書く。
- 略: `PROTO` = `proto/kokewm/policy/v1/policy.proto`、`KP/` = `crates/koke-policy/src/`、`KC/` = `crates/kokewm-core/src/`、`CS/` = `policy/`、`計画` = `docs/design/m8-plan.md`。

## 0. 概要

段 5 は M8 の段 K と波 W-T、W-C、W-O が作り、M8 のマージで凍結する。足し算だけ(ADR-022 決定 1、5)で、段 2–4 の面と意味の読みは変えない(段 4 は T10 で凍った)。段 5 の面は**作ったものだけ**: 削ったものの番号は `reserved` にして後の段へ回す。凍結の候補の後に段 5 の面に足すものが見つかったら、足す前にユーザーに聞く。 注(2026-12-05、段 5 の 4 度目の改め。judgment-log 147.1 の J-12198): M8 が `main` に入った後に、ホバーの知らせのため段 5 の面に事象の枝 `Event.pointer_hover = 16` と列挙 `HoverCause` を足した。この段落の「足す前にユーザーに聞く」のとおり聞き、ユーザーが「段 5 に足す (Recommended)」と答えた。「M8 のマージで凍結する」はこの改めについて覆った(最後の凍結は R の後のまま)。 注(2026-12-06、段 5 の 5 度目の改め。judgment-log 148.1 の J-12266、J-12268): (1) mako の通知のクリックの直しのため `ActivationToken.from_press = 2` を足した。この段落の「足す前にユーザーに聞く」のとおり聞き、ユーザーが「KM1+KM2+KM5 (Recommended)」と答えた。「M8 のマージで凍結する」と ADR-022 決定 2 の「その後の足し算は次の段」はこのフィールドについて覆った(最後の凍結は R の後のまま)。(2) 同じ波で、ユーザーの答え「KW1 で直す (Recommended)」が「段 2–4 の面と意味の読みは変えない」を、段 3 の `Request::Toplevel` の表の行 1、6、9 と DefaultPolicy の項について覆した: 許したタスクバーの最小化した窓の戻しは、版 3 からのどの版でも activate として仕上げる(線は変えない。m6-stage3-freeze 3 章と ADR-022 の T3 の注)。凍った段 3 のメッセージ(`ToplevelAction.set_minimized`、`ToplevelRequest`)の `PROTO` の注も変えた(記述子はソースの情報を持たないので、`tier3.binpb` も `tier5.binpb` も注では変わらない。judgment-log 148.2 の J-12277)。

9764574a で分かったこと(この案の形を決めたもの):

1. **新しい命令、事象、要求は要らない**: 3 つの機能はどれも段 3 か段 4 のメッセージへのフィールドか列挙の値の足しで足りる。`Command`/`Event` の 102–199、`UiDeclare` の 3、`OverviewNode` の 6(`KEPT_FOR_LATER`)は使わない。`OverviewBody` の 6 は永久に使わない(A9)。 注(2026-12-05、段 5 の 4 度目の改め。judgment-log 147 章): 凍結の候補の後に、ホバーの知らせ(ポインタの下の窓)のため事象を 1 つ足した(`Event.pointer_hover = 16`。ユーザーの答え 147.1 の J-12198)。新しい命令と要求はまだない。16 は 100 より下の空きで、`Command`/`Event` の 102–199 は使わない。
2. **`ChangeReason`、`GroupSwitchCause`、`UiInteraction` に値を足さない**: 段 2–4 の読み手は知らない列挙の値でメッセージを丸ごと捨てる(`KP/wire/convert.rs:334-339` の `BadEnum`)。送りは `INTERACTIVE` のまま、モードの ID は段 5 の接続だけの任意のフィールド(J-5392 と同じ形)。 注(2026-12-05、段 5 の 4 度目の改め): 新しい列挙 `HoverCause` は kokeWM からポリシーへ行く段 5 の最初の列挙(ここの 3 つの列挙には値を足していない)。`HoverCause` は段 5 の事象 `PointerHover` の中だけにあり、段 2–4 の接続には事象ごと送らない(`tier::outgoing`)ので、段 4 以下の読み手の `BadEnum` は起きない。段 5 の読み手は知らない値と UNSPECIFIED を捨てる(Rust は `BadEnum`、C# のホストは null。4 章の注)。
3. **上限は契約の固定の値**: Welcome の `DeclarationLimits` に足さない(影の数と範囲、live の規則、持ち上げの距離)。後で上げるなら後の段で知らせる。
4. **段の門は部分ごと**: C# の `TierGate` は段 4 の塗りをもう外して送っている(`TierGate.cs:62-100`、`:215-232`)。段 5 の部分も外して送る(デコレーション、カーソル、expo を丸ごと落とさない。J-8419)。外しは上の段から順に行い、最後に版を判定し直す(2 章。J-8438)。Rust の `Command::version` は中身で 5 を出し、`DeclareOverview` も中身で 4 か 5 にする(今は定数 4、`KP/contract.rs:946-950`)。
5. **新しいシェーダはない**: 試用の印とパイプラインの暖めに足すものがない。

## 1. 凍結の表(段 5 で足すもの)

「なければ」は、そのフィールドを送らないときの意味。凍結するのは番号、名前、型、oneof の所属、列挙の値と、この表の意味。「波」は作る波(削ったら `reserved`)。「留める試験」は凍結の後に意味を留める試験の案(名は作る波が確かめる)。

### 1.1 契約の入口(今のメッセージに足すフィールド)

| 場所 | 番号 | 型 | 意味(なければ) | 波 | 出どころ | 照らし(9764574a) | 段 [2, 4] のホストから見ると | 留める試験 |
|---|---|---|---|---|---|---|---|---|
| `UiStyle.text_shadows` | 36 | `UiTextShadows` | 文字の影。文字の項目なので継承する(ない: 親の解いた値。空で在る: 影なし) | W-T | U: 頼み 6、J-8158 | 空き(文字の組 30–35 の次) | 送られない(kokeWM から UiStyle は行かない)。送れば版 5 として `NotInVersion` | `compatibility.rs` の `the_fifth_stage_s_entries_are_the_freeze_table_s`。koke-ui の継承の L0 |
| `DeclareCursor.live` | 7 | `CursorLive` | 木の動きを再生するカーソル(ない: 段 3 の読み。休みの形で尺度ごとに 1 回描き、動きと pressed は無視) | W-C | U: 頼み 8、Note 8 | 空き(`brightness = 6` の次) | 送れば版 5 として `NotInVersion`。段 3/4 のホストの pressed を持つ木は休みのまま | L0 の live の検べの表。L2 の「段 3/4 のホストの木は押しで変わらない」 |
| `OverviewAction.send_window` | 9(oneof `kind`) | `OverviewSend` | 窓をモードの出力の格子のワークスペースへ送る。入力(キー、クリック、放し、落とし)の動作だけで、ドラッグの放し(`OverviewDrag.on_release`)の動作には置けない(K1。1.5) | W-O | U: J-3454、ADR-032 決定 15、A12 | 空き(`show_under_pointer = 8` の次) | 送れば `DeclareOverview` が版 5 として `NotInVersion`(モードごと。SDK が外すので出荷のホストは送らない) | L0 の段の門。L1 の `TierGate` の外し |
| `OverviewInput.on.drop` | 5(oneof `on`) | uint32 | GROUP の `for_each` の型紙の place(源は `GROUP_GRID` だけ。J-8442)。その型紙の窓を持ち上げて放すと `action` が動く。その型紙のクリックは押した時でなく、持ち上げの距離を越えずに放した時に動く。持ち上げと飛行の窓はそのモードの GROUP の道(expo)の縮図として描き、その道の予算、試用の印、隔離に数える | W-O | 同上 | 空き(`on` は 1–3、`action = 4` は oneof の外) | 同上 | L0 の押しの状態機械。L2 の「動かさない押しは放しで窓を見せる」 |
| `WindowChanged.overview` | 4 | `OverviewModeId` | ワークスペースか位置が変わった送りのモード(reason は `INTERACTIVE`)。何も変わらない送りでは `WindowChanged` を出さない。ない: 送りでない(J-8444) | W-O | J-8413 | 空き(1–3) | 送らない(`tier::outgoing` が段 4 以下で落とす)。同じ `WindowChanged{INTERACTIVE}` を受ける(移動の落としのワークスペースの付け替えと同じ形) | L0 の段の門(出)。L2 の段 4 と段 5 の接続の比べ |
| `UiBinding.chase` | 6 | `UiAnimation` | live の木の ANGLE の binding で、描く値が読みを追う動き。読む値が変わる入力ごとにその時刻から、その時に描いていた値を読みに一番近い回りへ 360 の倍数で動かして始め直す。時の動きは速さを持たずに曲線の始めから、ばねは描いていた速さを持って。戻りは描いていた値と速さから始まる。`chase` か `spin_back` があると、戻りの途中で源がまた on になっても(新しい押し、取り消しの後に戻ったポインタ)、源が最初の角を読むまで戻りを続け、その角は宣言の値でなくその時に描いていた値の近くへほどく。ない(か NONE): 読みをそのまま描く(今の読み)。ANGLE でない binding では `INVALID`。注(2026-11-24、C4。judgment-log 132.6 の J-9068): 前の文は「入力ごとに…始め直す」「戻りの途中の新しい押しは、その押しが最初の角を読むまで」。C2 の振る舞い(J-9043、J-9065)に合わせて直した(`PROTO` の注も同じ。記述子は変わらない) | ROT(132 章) | U: J-9039 | 空き(0eac8fb9 で照らした。`UiBinding` は 1–5 で予約なし) | 送れば版 5 として `NotInVersion`(`UiNode::needs` が数える)。段 5 の SDK は段 4 以下の接続へその binding を丸ごと外す | `compatibility.rs` の `STAGE5_FIELDS`、L0 koke-policy の検べと clamp の表 |
| `UiBinding.spin_back` | 7 | `AnimationSpec` | 源が切れた後の戻り(放し、取り消し、binding が取り去られた時): 描いていた値から、回った回りを全部持って、この長さと曲線で(ほかの項目は読まない)、速さを持たずに戻る。長さは `duration_ms` に 1 度ごとの `spin_back_ms_per_degree` を足したもの(kokeWM の上限まで)。新しい押しは `chase` の行のとおり。ない: 今の戻り(性質のばね、なければ SMOOTH で、宣言の値に一番近い回りから、速さを持って。取り消しは止まって)。PRESS の ANGLE の binding でだけ(ほかは `INVALID`) | ROT(132 章) | U: J-9039 | 同上 | 同上 | 同上 |
| `UiBinding.spin_back_ms_per_degree` | 8 | float | 戻りが 1 度ごとに足す ms(0..=10 に clamp)。0: `duration_ms` だけ。`spin_back` なしに 0 でないと `INVALID` | ROT(132 章) | U: J-9039 | 同上 | 同上(0 でなければ。NaN も) | 同上、`stage5_breaking` の型替えの行 |
| `UiContent.window_app_icon` | 6(oneof `kind`) | `Empty` | 窓の解決済みアプリアイコンを出力の尺度で描く葉。ポリシーは位置、大きさ、スタイルを指定し、アイコンのバイトは kokeWM が持つ | W1 | U (アプリアイコン契約) | 空き(`icon = 5` の次) | 送れば版 5 として `NotInVersion` | Rust の wire 往復、`compatibility.rs` の `STAGE5_FIELDS` |
| `Event.pointer_hover`(2026-12-05 の改め) | 16(oneof `kind`) | `PointerHover` | ポインタの下の窓の知らせ(1.2 の `PointerHover`)。ポリシーはその窓をフォーカスできる(フォーカスがマウスに従う)。ない: 知らせなし(改めの前の読み) | 普段使い(judgment-log 147 章) | U: 147.1 の J-12197、J-12198 | 空き(`overview_custom = 15` の次。100 より下の最初の空き。43281455 で照らした) | 送らない(`tier::outgoing` が段 4 以下で事象ごと落とす。C# の `TierGate.Hears` も段 5 より下で聞かない) | `compatibility.rs` の `STAGE5_FIELDS`、`tier::tests::a_pointer_hover_goes_to_version_5_alone`、wire の `a_pointer_hover_*` の 3 つ |
| `ActivationToken.from_press`(2026-12-06 の改め) | 2 | bool | トークンは、それを作ったクライアントの面の上の押し(ポインタのボタンが下りる。kokeWM が触れの入力を受けるようになれば、触れた点が下りる)のシリアルで、トークンの席で、トークンの寿命(30 秒。`PRESS_LIFETIME`、m7-stage4-freeze 1.7)より前でなく作られ、その押しがその席の最新の押しかキーだった(押しとトークンを作るまでの間に、その席でほかのボタンも機器のキーも下りていない): 今クリックした通知やパネル。`from_focused` と同じく作った時に決まる。ない: false(改めの前の読み。この事実より古い kokeWM も) | 普段使い(judgment-log 148 章) | U: 148.1 の J-12268 | 空き(`from_focused = 1` の次。予約なし。f55ad6f0 で照らした) | 送らない(`tier::outgoing` が段 4 以下で false にする)。改めの前のホストは知らないフィールドとして飛ばす | `compatibility.rs` の `STAGE5_FIELDS`、`tier::tests::a_tokens_press_goes_to_version_5_alone`、wire の `a_token_says_whether_it_was_made_with_a_click` |

- 段 5 で足さないもの: `Hello`、`Welcome`、`ToPolicy`、`FromPolicy` の枝、`Command`、`Event`、`Request` の枝、`DeclarationKind`、`DeclarationRefusal`、`UiEventKind`、`UiInteraction`、`ChangeReason`、`GroupSwitchCause`、`ActivationSource` の値、`OverviewSymbol` の値(`CARRIED_OVER` は入れない。J-8415)。 注(2026-12-05、段 5 の 4 度目の改め。judgment-log 147.1 の J-12198): 例外が 1 つある: `Event` の枝 `pointer_hover = 16`(ホバーの知らせ)。0 章の「足す前にユーザーに聞く」の問いへのユーザーの答え「段 5 に足す (Recommended)」による。ほかの `Command`、`Event`、`Request` の枝はまだ足さない。
- 注(2026-11-24、段 5 の改め。judgment-log 132.2): `UiBinding` の 6–8 は凍結の候補の後の足し(頭の状態の行)。C1 は契約だけで、kokeWM は版 5 の接続で 3 つを受けて検べて運ぶが、まだ描かない(読みをそのまま描き、戻りは今のまま)。追いと戻りの振る舞いは同じ章の C2 で入れる(1.4 の後の注)。古い読み手(M7 と、この改めの前の M8)は 3 つを読み飛ばし、今のとおり描く。
- 注(2026-12-05、段 5 の 4 度目の改め。judgment-log 147 章): `Event.pointer_hover` は凍結の候補の後の足し(頭の状態の行)。kokeWM は版 5 の接続にだけ送り(`tier::outgoing`)、ポインタの下の窓が変わったとき、握りの終わり、迎えと戻しの言い直しで送る(1.2 の `PointerHover`)。古い C# のホスト(M7 と、この改めの前の M8)は知らない枝として落とす(`WireMapping.ToSdk` の `_ => null`)。改めの前の kokeWM は送らない。
- 注(2026-12-06、段 5 の 5 度目の改め。judgment-log 148 章): `ActivationToken.from_press` は凍結の候補の後の足し(頭の状態の行)。版 1 のメッセージへの段 5 のフィールドで、上の「段 5 で足さないもの」(枝と値)には当たらない。kokeWM は版 5 の接続にだけ言い(`tier::outgoing` の `of_version_4` が版 4 以下で false にする)、トークンを作った時に決める(`app::activation` の `token_created`。ポインタのどの押しも `activation_pressed` が、機器のどのキーも `activation_key_pressed`(2026-12-11 に `activation_input_went_down` と改め、ポリシーの答えを待って溜めた押しとキーも溜めた時に数える。151 章の FOCUS#1)が、席の最新の押しを決め直す)。SDK は init の性質 `ActivationToken.FromPress` と選べる規則 `Activation.FromFocusedOrClicked` で見せ、既定の規則(`Activation.FromFocused`)と FloatingPolicy は押しを読まない。古い C# のホスト(M7 と、この改めの前の M8)は知らないフィールドとして飛ばす。改めの前の kokeWM は言わない(規則は `FromFocused` と同じになる)。

### 1.2 新しいメッセージ

#### `UiTextShadows` と `UiTextShadow`(W-T)

```proto
// At most 4, drawn back to front under the node's text. Version 5.
message UiTextShadows { repeated UiTextShadow items = 1; }

// A shadow, a glow or an outline of a text's glyphs: their coverage grown by spread, then
// blurred. Its color, offsets and blend move without kokeWM drawing it again; its radius and
// spread make it draw again. Version 5.
message UiTextShadow {
  fixed32 color = 1;
  // How far the blur reaches, logical px 0..=64 (a Gaussian of a third of it, as UiShadow's
  // radius). 0: a hard edge.
  float radius = 2;
  // Logical px, -64..=64 each.
  float offset_x = 3;
  float offset_y = 4;
  // How far the glyphs' outline grows before the blur, logical px 0..=16 (with radius 0: an
  // outline of this width).
  float spread = 5;
  // Absent: NORMAL.
  optional UiBlend blend = 6;
}
```

| フィールド | 意味 | 範囲(越えたら) | 留める試験 |
|---|---|---|---|
| `items` | 後ろから前へ。文字のノードの空でない文字の下だけ(アイコン、画像、client area、カーソルの木には描かない)。描くだけ(レイアウト、当たり、insets に効かない) | 4 個まで(5 個以上は `INVALID`、`TooManyTextShadows`) | L0 koke-policy、L1 `Resolver` |
| `color` | 影の色(契約の SDR の色、blend space の値のまま)。文字の色の α は掛けない。ノードの不透明度と tint は掛かる | — | L2 の部品の tint |
| `radius` | σ = radius / 3(箱の影と同じ読み) | 0..=64。範囲の外は clamp、NaN と無限は宣言を断る。注(2026-11-20、P0-T): 測って 64 を勧めた(重さは半径でなくマスクの上限で決まる。J-8463)。注(2026-11-20、W-T の T1): 定数 `MAX_TEXT_SHADOW_RADIUS`、`PROTO` の注(と生成した Rust と C# の写し)、この行を 0..=32 から 0..=64 にした。L0 の clamp の表を 64 と 64.5 にして赤を見てから(J-8522、J-8528) | L0 の clamp、L3 の光の裾 |
| `offset_x`、`offset_y` | 置く位置のずれ(物理 px に丸める) | -64..=64、clamp | L3 の硬い影(半径 0 は文字をずらしたものと ±1 code) |
| `spread` | ぼかす前に輪郭を太らせる量(半径 0 なら縁取りの太さ) | 0..=16、clamp | L0 koke-text の点の膨らみ |
| `blend` | 箱の影と同じ blend(Aero の `Blended` で描く) | 今の `UiBlend` の値 | L2 の部品の `Blended(Add)`(`Blended` の平面の描きは koke-render の L3 `decoded_textures_and_planes_blend_as_the_cpu_reference`)、e2e の見本の光(`Glow` は ADD)。注(2026-11-20、W-T の見直し): 「L3 の ADD の光」を改めた(文字の影の L3 は normal の blend だけ。J-8569) |

- 型を `UiShadow` と分ける理由(J-8402): 範囲(箱の影は 0..=256)と spread の意味(箱を広げる / 輪郭を太らせる)が違い、使い回すと暗黙の約束になる。番号は `UiShadow` と同じ並び。
- 上限は契約の固定の値で `DeclarationLimits` では知らせない(`MAX_SHADOWS` と同じ扱い)。

#### `CursorLive`(W-C)

```proto
// A cursor that plays its tree's motion against the pointer and the buttons held anywhere.
// Version 5. Only with a tree look.
message CursorLive {
  // The buttons whose press counts: bit 0 BTN_LEFT, 1 BTN_RIGHT, 2 BTN_MIDDLE, 3 BTN_SIDE,
  // 4 BTN_EXTRA. 0: all of them. Other bits: refused.
  uint32 buttons = 1;
}
```

| フィールド | 意味 | 範囲(越えたら) | 留める試験 |
|---|---|---|---|
| `buttons` | 押しに数えるボタンの組。どこで押したかを問わない(kokeWM が自分で使う押しも数える) | ビット 0–4。ほかのビットは `INVALID` | L0 の表(0x20 の断り)、L2 の「左だけの組は右を無視」 |

- `CursorLive` を bool にしない(後の段でフィールドを足せる)。押した点に残る波紋を選べば(計画 10 の Q5 の (b))`UiNode mark = 2` を足す。選ばなければ 2 は空けておくだけ(予約しない)。

#### `OverviewSend`(W-O)

```proto
// A window sent into a group of the mode's output's grid of groups. Version 5.
message OverviewSend {
  oneof window {
    // The window a `drop` input lifted (only with `drop`).
    Empty dragged = 1;
    // The topmost shown window under the pointer in a GROUP view (as show_under_pointer finds it).
    Empty under_pointer = 2;
    // The chosen item, a window (window sources only).
    Empty chosen = 3;
  }
  oneof to {
    // The GROUP view's item under the pointer (a drop's release, or a key's time).
    Empty to_under_pointer = 4;
    // The chosen item, a group (group sources only).
    Empty to_chosen = 5;
    // The output's grid's cell of this number, row by row (1..=64; holes count, as INDEX).
    uint32 to_number = 6;
    // The cell next to the window's own group that way (UNSPECIFIED refuses the message, as
    // OverviewAction.direction's; K1).
    SnapEdge to_direction = 7;
  }
  // After it: show that group as show_group does, and close. False: the mode stays open.
  bool follow = 8;
}
```

| フィールド | 意味 | 範囲と組の検べ(越えたら `INVALID`) | 留める試験 |
|---|---|---|---|
| `window.dragged` | `drop` で持ち上げた窓 | `drop` の入力だけ | L0 の検べの表 |
| `window.under_pointer` | GROUP の見えのポインタの下の一番手前の見えている窓 | GROUP の源のモードだけ | L0 の「GROUP でない源の `under_pointer` の断り」 |
| `window.chosen` | 選んでいる項(窓) | 窓の源だけ | L0 |
| `to.to_under_pointer` | ポインタの下の項のワークスペース(放しの時か、キーの時) | GROUP の源のモードだけ | L2 の送り、L0 の「GROUP でない源の `to_under_pointer` の断り」 |
| `to.to_chosen` | 選んでいる項(ワークスペース) | ワークスペースの源だけ | L0 |
| `to.to_number` | 出力の格子の n 番目(行ごと、穴も数える。INDEX と同じ) | 1..=64(`KP/overview.rs` の `MAX_ITEMS`、kokeWM が 1 つの型紙に描く項の数。K1) | L0 の穴のある格子 |
| `to.to_direction` | 窓の今のワークスペースのセルの隣 | UNSPECIFIED と知らない値は wire の誤り(`BadEnum`。枠ごと捨てる。段 4 の `OverviewAction.direction` と同じ読み。K1) | L0 の端 |
| `follow` | 送った後に送り先を `show_group` と同じ道で見せて閉じる。偽: モードは開いたまま。`drop` の動作でも許す(計画 10 の Q8 の (b)) | — | L2 の `follow`、L0 の「落としの `follow` は通る」 |

- 9 は後の置き場の選び(落とした位置 / 元の位置)のために空ける(予約はしない)。焦点のある窓を送る `window.focused` は、計画 10 の Q7 で (b) か (c) を選んだときだけ 10 に足す(選ばなければ空けておくだけ)。置き場は契約に載せず kokeWM の決まり(計画 10 の Q9 の答えで 1 つ)。注(2026-11-20、ユーザーの答え): Q7 は (a)(ドラッグだけ)で、`window.focused` は足さない。10 は空けておくだけ(judgment-log 126 章の J-8763)。
- 送りの当て方(契約の意味として凍らせる。J-8413): kokeWM が決まりで当てる(`SetGroup`、計画 3.3 の置き場の表のとおり普通の窓のドラッグの送りだけ同じ出力の上の `Place`、`Raise`)。ポリシーへの往復はしない。ポリシーは `WindowChanged{INTERACTIVE}` で知る(段 5 の接続には `overview`)。ワークスペースか位置が変わった送りで知らせ、何も変わらない送りでは知らせない(J-8444)。送り先はモードの出力の格子だけ(窓は同じ出力に残り家を保つ)。送る直前に窓、出力、送り先を確かめ直す: 窓がもうない、持ち上げの間に別の出力へ動いた、送り先が格子にないときは送らない(DEBUG の行だけ。J-8440)。遷移: 開いた概観からの送りは最小化と戻しの遷移を起こさず、動くのは飛行だけ(J-8449)。焦点(計画 10 の Q10。勧めの (a)): 送った窓が焦点を持ち送り先が見えていなければ、その出力の見えているワークスペースの一番手前の見えている窓へ焦点を移す(なければ焦点なし。`follow` では送った窓のまま。J-8448)。家族(計画 10 の Q11。勧めの (a)): 親と一時の子の窓をまとめて送り、同じだけずらす(J-8450)。持ち上げの間の Escape と開閉のキーは送らずに閉じ、モードの出力の外の放しは取り消し(J-8451)。Q10、Q11 の答えで (b) を選べば、その文を替える。置き場の細部(計画 10 の Q9)は答えの後にこの段落へ 1 文で書く: (a) なら「普通の窓のドラッグの送りは掴んだ点を保って落とした所へ置き出力の内に収める。最大化、全画面、snap の窓とキーの送りはワークスペースだけ」、(b) なら「どの送りもワークスペースだけ。同じワークスペースへの送りは何もしない」。注(2026-11-20、ユーザーの答え。judgment-log 126 章の J-8765–J-8767): Q9 は (a): 普通の窓のドラッグの送りは掴んだ点を保って落とした所へ置き、出力の論理の矩形の内に収める(出力より大きい窓は左上へ、家族はそれぞれ出力の内に。124.3 の J-8649)。最大化、全画面、snap の窓とキーの送りはワークスペースだけ。Q10 と Q11 は (a) で、上の焦点と家族の文のまま(`follow` の焦点は 124.3 の J-8653 の形)。
- 注(2026-11-20、W-O の O1。判断は judgment-log 124.3 の J-8642–J-8660): kokewm-core が `drop` と送りを入力にした(`KC/app/overview/modes/contract.rs`、`declared/mode.rs` の `On::Drop` と `Action::Send`)。押しの状態機械(`open/pointer.rs` の `Press`: 押した時のノード、項、窓と掴んだ点を持ち、放しで判じ直さない。8 論理 px を越えて持ち上げ、越えなければ放しでクリック)と送り(新 `open/send.rs`)を、計画 10 の Q7–Q11 の勧めで作った。送り先はモードの出力のワークスペースの格子(`GROUP_GRID` と同じ集め方)、送る直前の確かめ直しは窓、出力、格子の順で、送らなければ窓の ID と理由だけの DEBUG の行。付け替えは遷移なしの `State::reassign`(コードの真: `SetGroup` はもともと最小化と戻しの遷移を起こさない。J-8652)。`follow` の焦点は、窓の管理の不変条件(焦点は見えている窓)のため、送りの時に勧め (a) の規則で見えている窓へ移し、ポリシーの答えで送り先が見えたら送った窓へ戻す(J-8653)。kokectl の数は `effects status` の概観の節に送りと送らなかった数(J-8654)。飛行と持ち上げた窓の描きは O2、SDK と既定の expo の `drop`、C# のホストを通す家の L2、L3、e2e は O3。
- 注(2026-11-20、W-O の O2。判断は judgment-log 124.3 の J-8661–J-8673): 持ち上げた窓と縮図の飛行を描くようにした。純粋な新 `KC/app/overview/open/flight.rs`: 持ち上げはタイルの写しを、押した点がポインタの下に来るだけずらしたもの。飛行は放した所(キーの送りと家族の窓は描かれていた所)の四隅から、そのフレームのタイルの四隅へ、四隅を p で補間して毎フレーム homography を作る(既定の expo では平行移動)。p は SDK の既定のばね(`SpringSpec::SMOOTH`)で、放しのポインタの速度を道の向きに写した値を始めの速度にする(±20/秒まで。J-8663)。描けない四隅(有限でない、裏、面積なし、凸でない)はすぐ着き、放した所がもうタイルの描く所(四隅が 0.5 物理 px の内。既定の expo のふつうの落としは掴んだ点が放した所に残るのでこれ)なら飛ばずフレームも求めない(J-8666)。同時に 4 つまで(5 つ目で古いものが着く)。状態の側は新 `open/carry.rs`(毎フレームの持ち上げと飛行の写し、着いた飛行を外す)。描きは `overview_draw` の追加のノード(`nodes::Carried`)で、一番手前に、そのモードの GROUP の道(expo)の縮図として描き、expo の試用の印と予算に数え、元のタイルからその窓を外し、当たりは持たない(下のタイルが hover と落とし先)。飛行はモードの動き(`moving`、`declared_deadline`)に数え、着けばフレームを求めない。タイルの外やモードの出力の外で放した窓、送らなかった窓は元のタイルへ飛んで戻る。モードが閉じれば飛行は着き、作り直しではモードごと消える(送りは当たったまま)。L3(持ち上げのフレーム、飛行の終わり、持ち上げ中のロスト)は書いたが、GPU の回(Q38 の答えの後)まで回していない。
- 注(2026-11-20、W-O の O3。判断は judgment-log 124.3 の J-8674–J-8686): SDK に送りを入れた(名は計画 3.3 の案のまま): `OverviewTrigger.Drop(int Node)`、`OverviewAction.SendWindow(SendWindow Window, SendTarget To) { Follow }`、`SendWindow.Dragged`/`UnderPointer`/`Chosen`、`SendTarget.UnderPointer`/`Chosen`/`Number(uint)`/`Direction(SnapEdge)`、便宜の `OverviewAction.SendDragged()`、事象 `Event.WindowChanged.Overview`(`OverviewModeId?`)。組の誤りは計画の `ArgumentException` でなく、今の SDK の形のとおり `OverviewDeclaration.Of` の `OverviewException`(1.5 の断りの表と同じ規則を 1 つずつ。モードの源と節点を見ないと決まらないため。J-8678)。`TierGate` の外し(K)は wire の上で働くので SDK の新しい型にもそのまま効く(段 4 の接続には `drop` のない expo、版 4、警告 1 回)。既定のパッケージの expo は入力の最後に `Drop(0) → SendDragged()`(計画 10 の Q7 の勧め (a)。cube と 2 つの切り替えは変えない。J-8416)。これで既定のパッケージの宣言の写しは段 5(K の書き手。`declared_copy` の `expo_that_sends` の試験が見ている形と、C# の版 5 の expo が同じであることを L1 で留めた)になり、M7 の読み手(9764574a の `FormatError::Stage`、`stage != 4`)はそれを丸ごと使わない(4 章のロールバックの注のとおり。変えない。J-8680)。`testdata/tier4/overview-default` は「段 4 の接続が受ける形」としてホストの `TierGate` を通して書く(expo の `drop` は外れ、変わるのは expo の revision と about だけ。J-8679)。C# のホストを通す家の L2(`homes_csharp` の `the_csharp_default_host_brings_a_window_sent_in_the_expo_home`、`check-cs.sh` が回す)、e2e `nested_overview::nested_expo_drag_send`(`E2E_SMOKE` に登録。GPU の回で回す)、`docs/daily-use.md` の「expo で窓を別のワークスペースへ送る(M8 の版)」。
- 注(2026-11-28、M8 の Codex の見直し R の W1。判断は judgment-log 145.4 の J-11234–J-11240、J-11244。契約の形は変えない): 送りの当て方の細部をコードで揃えた。(1) 知らせの順: 付け替え、焦点の規則(Q10 (a))、FocusChanged の後に `WindowChanged{INTERACTIVE}`(その World の焦点はもう見えている窓。J-11234。FocusChanged は送りが焦点を動かすときだけ: J-11261)。(2) 置き場の例外(ユーザーの R の問い 1 の答え (a)。judgment-log 145.1 の J-11128): 置くと別の出力の窓になる窓(出力より幅の広い窓を左上へ置くとき)は置き場を変えずにワークスペースだけ替え、持ち上げた窓がそうなら家族も置かない。出力の判じは窓の管理と同じ(重なりの最大、等しければ後の出力。J-11235)。落としの置き場は、ポリシーの新しい大きさのために待っている置き場より勝つ(J-11237。待っている置き場はその大きさのまま落とした所へ移り、戻り先も移る。今と同じ置き場の落としも勝つ。置き場が出力に残るかは窓がこれから取る大きさでも判じる: J-11253–J-11255)。(3) `window.under_pointer`: クリックのものは押しが見つけた窓(放しで判じ直さない。押しに窓がなければ送らない。J-11236。すぐ当たるクリックは、どのノードのクリックでも押した点の GROUP の見えで探す: J-11256)。開いたモードが運ぶ窓(持ち上げた窓と、着くフレームまでの飛行と、最後に描いたフレームが運ぶ窓として描いた窓)はどのタイルにもない(J-11244、J-11257)。`to_under_pointer` と落とし先は GROUP の見えの項だけ(J-11238)。(4) 遷移: 送りでワークスペースが変わる窓は、走っているワークスペースの切り替えのスライドから外れる(J-11239)。(5) `follow` の答え: 同じ出力と同じワークスペースへのタスクバーの求めの答えは、モードの求めの答えにならない(J-11240)。

#### `PointerHover` と `HoverCause`(ホバーの知らせ。段 5 の 4 度目の改め、2026-12-05)

```proto
// Why kokeWM told a PointerHover. Version 5.
enum HoverCause {
  HOVER_CAUSE_UNSPECIFIED = 0;
  // The pointer moved onto another window than the last one told, or off every window.
  HOVER_CAUSE_MOTION = 1;
  // The window under a still pointer is another than the last one told (a window was raised,
  // lowered, hidden, shown, moved, mapped or unmapped), or a hold ended over another window;
  // and after each Welcome and each time the user gives the policy back, the window under the
  // pointer, even the same one or none.
  HOVER_CAUSE_SCENE = 2;
  // The pointer moved within the window last told, which does not have the window focus: told
  // only for the first motion after a change of the focus or a SCENE notice.
  HOVER_CAUSE_MOTION_UNFOCUSED = 3;
}

// The window under the pointer (a policy may give it the focus: the focus follows the mouse).
// A window is its surfaces, subsurfaces, popups and decoration (its resize margins too, and a
// fullscreen window); the desktop, layer surfaces and their popups, the input method's popup,
// the lock screen, a mode that owns the pointer and the outside of the outputs are no window.
// Nothing is told while the pointer is held (a button is down, a window is moved or resized,
// a popup grab holds); when the hold ends, the window under the pointer is told as SCENE if
// it is another than the last one told. Of one batch of the policy's commands, only the
// window under the pointer at its end is told. kokeWM does not wait for the policy: keys
// typed before its answer go where the focus was. A session of a lower version is not sent
// it. Version 5.
message PointerHover {
  // Absent: no window is under the pointer.
  PolicyWindowId window = 1;
  HoverCause cause = 2;
  // Where the pointer is.
  Point pointer = 3;
}
```

| フィールド | 意味 | 範囲(越えたら) | 留める試験 |
|---|---|---|---|
| `window` | ポインタの下の窓。窓はその surface、subsurface、popup、デコレーション(大きさ変えの縁も)、全画面の窓。ない: 窓なし(机、レイヤーの面とその popup、入力メソッドの popup、ロック、ポインタを持つモード(概観、screenshot の pick)、出力の外) | 見えている窓(知らせの前に送る World にある) | L2 `app::input::hover_tests` の `a_window_s_decoration_and_its_popups_are_the_window`、`a_layer_surface_and_the_outside_are_no_window`、`a_mode_that_takes_the_pointer_tells_no_window_and_its_end_the_window_there`(概観の開きで窓なし、終わりでその窓。ロックと pick も同じ `repoint` の道) |
| `cause` | 知らせた訳(下の表)。要る | UNSPECIFIED と知らない値は wire の誤り(Rust は `BadEnum("PointerHover.cause")` で枠ごと捨てる。C# のホストは事象を null にして落とす) | wire の `a_pointer_hover_of_an_unspecified_or_unknown_cause_is_refused`、C# の `KokeWmsHoverIsThePolicysEvent` |
| `pointer` | ポインタの位置(大域の論理 px。`Manage`、`Binding`、`InteractiveStarted` と同じ。ADR-022 決定 7)。要る。C# の SDK は `World.Pointer` に写す(`WireMapping.PointerOf`) | ない: `Missing("PointerHover.pointer")` | wire の `a_pointer_hover_without_its_pointer_is_refused`、C# の `AHoverSaysWhereThePointerIs` |

| `HoverCause` | 意味 | 留める試験 |
|---|---|---|
| `HOVER_CAUSE_MOTION` 1 | ポインタが最後に知らせた窓と別の窓へ動いた(か、どの窓からも出た) | L0 `input::hover::tests::motion_onto_another_window_or_none_is_told_and_motion_within_one_is_not`、L2 `crossing_windows_tells_each_window_once_and_motion_within_one_tells_nothing` |
| `HOVER_CAUSE_SCENE` 2 | 動かないポインタの下の窓が最後に知らせた窓と別になった(窓の上げ、下げ、隠し、見せ、移動、map、unmap、ワークスペースの切り替え)か、握りが別の窓の上で終わった。それと、迎えと戻しごとの言い直し(同じ窓でも窓なしでも) | L2 `what_changes_under_a_still_pointer_is_told_as_scene`、`a_policy_batch_tells_only_the_scene_it_ends_with`、`no_notice_*` の 3 つ、`a_reset_ends_the_hold_and_tells_the_window_there_as_scene`、`app::policy::tests::tier5_hover` の版 5 の 2 つ |
| `HOVER_CAUSE_MOTION_UNFOCUSED` 3 | ポインタが最後に知らせた窓の中で動き、その窓に窓のフォーカスがない。フォーカスの変わりか SCENE の知らせの後の最初の動きだけ | L0 `a_focus_change_arms_one_motion_unfocused`、`a_scene_notice_arms_one_motion_unfocused`、L2 `a_motion_within_an_unfocused_window_after_the_focus_moved_is_told_once` |

- 送る時(凍結の表の意味として凍らせる): 握り(どれかのボタンが押されている、窓の移動か大きさ変えの最中、popup の掴み)の間は送らない。握りの終わりにポインタの下が別の窓なら SCENE。ポリシーの命令の 1 つの束では、その終わりのポインタの下の窓だけ。kokeWM はポリシーを待たない(答えの前に打ったキーはそれまでのフォーカスへ)。版 5 の接続にだけ送る(2 章)。どの窓を知らせたかは World に入れない(決定 7)。
- 値は今決めた(judgment-log 147.2 の J-12201): 後の値(自動の上げのための DWELL など)は後の段(ADR-022:46)。
- Sway の `focus_follows_mouse` の写し: `yes` は窓のある MOTION でフォーカス、`always` は MOTION と MOTION_UNFOCUSED で(SDK の `PolicyBuilder.FocusFollowsMouse`。SCENE ではフォーカスしない)。
- 作り: kokeWM の純粋な `KC/input/hover.rs`(`HoverEdge`)と app の糊 `KC/app/input/hover.rs`、bridge の `Change::Hover`(`docs/architecture.md`)。判断は judgment-log 147.2–147.5。

### 1.3 列挙の値

| 列挙 | 足す値 | 段 | 意味 | 段 [2, 4] のホストから見ると | 留める試験 |
|---|---|---|---|---|---|
| `UiProperty` | 10 `UI_PROPERTY_TEXT_SHADOWS` | 5 | 同じ数と blend の文字の影の色とずれを動かす。半径と spread はすぐ切り替える | 送れば `UiDeclare`/`UiPatch`(ノードを持ち込む op。`SetMotion` の `UiMotion` は性質を持たないので版 3 のまま。K2)/`DeclareCursor` が版 5。段 4 以下の読み手は `BadEnum` | L0 の再生の channel、`STAGE5_VALUES` |
| `UiBindTarget` | 11 `UI_BIND_TARGET_TEXT_SHADOW_MIX` | 5 | 文字の影の色を `mix_to` へ(precision は Fraction、範囲 0..1) | 同上 | L0 koke-ui |
| `UiInputComponent` | 7 `UI_INPUT_COMPONENT_ANGLE` | 5 | 源の向きの角(度、時計回り、+X が 0)。1.4 の定数で連続にほどく。M8 では live カーソルの木の中だけ | 同上(`DeclareCursor` が版 5) | L0 の `Heading`、L0 の live の検べの表 |
| `UiStateAtom` | 14 `UI_STATE_ATOM_CAPTURED`(2026-11-27 の改め。144.1 の J-11504) | 5 | 窓そのものが共有されている: その窓の portal の窓のキャストか、カーソルだけでない ext-image-copy の toplevel のセッション(モニタの共有は数えない)。kokeWM が切り替え、どの窓かをホストに知らせない。窓の状態ではない(insets の場合にならない)。作り直しの入力にならない(1.5)。kokeWM が点けるのは 144.5 の S3 から(この改めの段では偽のまま。注(2026-11-28、144.5): S3 で点けた: 共有が 1 秒続いたら点き、最後の共有が終わって 3 秒で消える。値と意味は変えていない) | SDK は段 5 より下の接続で偽と読み、記録しない(宣言はそれに依らない)。生の宣言が空間か作り直しの入力にこれを持てば、その `UiDeclare` は版 5(`UiDeclare::version`、C# の `Version5Parts.In`)で、ホストの門が丸ごと落とす(原子は空間から外せない: 2 章の注)。段 2–4 の読み手は `BadEnum`。段 5 の前の候補の kokeWM も `BadEnum` でメッセージを丸ごと捨て、ホストの開きの束(`KC/app/policy/remote/channel.rs` の 111 行、`CS/Koke.Policy.Host/GenerationalPolicy.cs` の 413 行と 551 行)を失いうる: その組(改めた候補のホストと前の候補の kokeWM)は支えない(候補は場所で改める: J-9039 の先例。ホストと kokeWM は 1 つの入れで一緒に入り一緒に戻る。144.4 の J-11602) | `STAGE5_VALUES`、L0 koke-policy の `the_captured_state_makes_a_declaration_of_version_5`、C# の `ADeclarationWhoseSpaceOrRebuildHoldsCapturedIsOfVersion5AndDroppedBelow` |
| `UiStateAtom` | 15 `UI_STATE_ATOM_HAS_ICON`(2026-12-01 の改め) | 5 | 窓に解決済みのアプリアイコンがある。kokeWM が切り替え、`present` やスタイルの条件に使える。作り直しの入力にも置けて、変化は `UiStateNotice.atoms` の真偽値で伝わる | 空間か作り直しの入力にあれば版 5。段 4 以下の読み手は `BadEnum` | Rust の wire 往復、`STAGE5_VALUES` と `the_window_app_icon_and_has_icon_require_version_5` |
| `HoverCause`(新しい列挙。2026-12-05 の改め) | 1 `HOVER_CAUSE_MOTION`、2 `HOVER_CAUSE_SCENE`、3 `HOVER_CAUSE_MOTION_UNFOCUSED`(0 は UNSPECIFIED) | 5 | 1.2 の `PointerHover` の表。kokeWM からポリシーへ行く段 5 の最初の列挙 | 送らない(事象 `PointerHover` ごと。`tier::outgoing`) | `STAGE5_VALUES`、`STAGE5_ENUMS`、C# の `UiWireTests.Enumerations` |

- 段 5 の列挙の値は、段 3 か段 4 の型の中でも(`UiAnimation`、`UiBinding` の中など)送り手が段で門をする。

### 1.4 意味の読み(live カーソルの木。凍結の表の意味として凍らせる)

| もの | live の木での意味 | 越えたら | 留める試験(計画 3.2 の層) |
|---|---|---|---|
| `UiNode.pressed`(と pressed の style) | `buttons` のボタンが 1 つでも押されている間、全部のノードが pressed。空 → 非空と非空 → 空だけが境。live の木の画像の組(pin)と描くかの判定は休みと pressed の scene の和(J-8434) | — | L0 kokewm-core の「2 つ目のボタンは押しを始め直さない」、L2 の「どこの押しでも押した見た目」「pressed だけの画像が押すと出る」 |
| hover の style、HOVER_ENTER/LEAVE、FOCUS_GAIN/LOSS の track | ない | `INVALID` | L0 koke-policy の live の規則を 1 つずつ破る表 |
| APPEAR、PRESS、RELEASE、CLICK の track | APPEAR はこのカーソルが出始めたとき(範囲の切り替えで来たとき、クライアントが隠した後にまた出たときを含む)。PRESS は空 → 非空。空 → 非空 → 空の普通の放しで RELEASE と CLICK を 1 回ずつ(hover を問わない)。取り消し(VT のリセット、出力を出る、ロック)は RELEASE だけで CLICK を起こさない(J-8432) | — | L0 kokewm-core の「hover なしで CLICK が 1 回」「reset とロックで RELEASE だけ」、L2 の「隠した後に APPEAR」 |
| POINTER の源 | いつも on。成分は VELOCITY_X/Y、SPEED、ANGLE だけ。速度は大域の論理 px/s | X、Y、LENGTH は `INVALID` | L0 koke-policy の表(Pointer の X) |
| PRESS の源 | 押している間 on。起点は押した点、**大域の論理 px**(尺度の違う出力をまたいで連続)。放すと rate を持って戻る。ANGLE の不感帯は源に効かない(X、Y、LENGTH は動く)。注(2026-11-24、段 5 の改め。judgment-log 132.3 の J-9044、J-9045): ANGLE の binding に `spin_back` があれば、放しも取り消しも描いていた値から回りを全部持って速さなしに戻る。`chase` だけなら、描いていた値(追いの値)とその速さから戻る(取り消しは止まって) | — | L0 kokewm-core の「PRESS の不感帯の内でも X の binding は動く」、L2 の「尺度の違う 2 つの出力をまたいで連続」 |
| WINDOW_DRAG、WINDOW_RESIZE の源 | ない | `INVALID` | L0 koke-policy の表 |
| ANGLE | POINTER は速度の向き、PRESS は押した点からの向き。不感帯(1.6)は ANGLE の読みの性質: その内では前の角を保ち rate 0。rate は POINTER では時刻のある角の標本の差、PRESS では不感帯の外の角速度、初回は 0。ほどきと戻しは段を通した後の値に対し、前に駆動した値(最初は宣言の回転)に一番近い 360 の倍数の代表を選び、±1800 を越えたら 360 の倍数で戻してから的の範囲で clamp する(J-8433)。状態は入力の時に進め、出力の描く順に依らない。的は ROTATION だけ、段は `|out1 − out0| = |in1 − in0|` の Map だけ。注(2026-11-24、段 5 の改め。judgment-log 132.3 の J-9043、J-9046、J-9050): 戻しは ±3240(9 回り)を越えたら。`chase` は読む値が変わる入力ごとに、その時に描いていた値を読みに一番近い回りへ動かして始め直す。`chase` か `spin_back` があると、戻りの途中で源がまた on になっても(新しい押し、取り消しの後に戻ったポインタ)、源が最初の角を読むまで戻りを描き、その角は描いていた値の近くへほどく | ほかの的、Clamp、Rubber、傾きの違う Map は `INVALID`。`UiDeclare`、`UiPatch`、`EffectBinding` の ANGLE も `INVALID` | L0 koke-ui の `Heading` と `Binding::drive` の ANGLE の表、L0 koke-policy の表(Clamp の ANGLE、OPACITY の ANGLE) |
| 画像の look の `live` | ない | `INVALID` | L0 koke-policy の表 |
| 根の大きさ | 基の style の根の大きさが絵の箱。pressed の style が根の幅か高さを変えても箱は変わらず、kokeWM は断らずに基の箱に描く(はみ出しは箱で切る)。SDK の `CursorTree.Compile(root, live: true)` はそういう木を `DecorationException` で断る(J-8452) | SDK が断る(kokeWM は受ける) | L1 の `Compile(live)` の断り、L2 の「基の箱に描かれる」 |
| クライアントが隠したカーソル | 隠れている間は評価もラスタもフレームの求めもしない。押しの状態は入力で進め続け、また出たときに APPEAR(J-8452) | — | L2 の「隠した間はラスタもフレームの求めもない」 |
| 文字、アイコン、影、グラデーション、`text_shadows` | 今のカーソルの木のとおり描かない(J-8426) | — | L0 kokewm-core の look の golden |

- 上限は今のまま(64 ノード、根の 1 辺 256 論理 px、ラスタの 1 辺 256 px、track と binding の和)。
- 注(2026-11-20、W-C の C1。判断は judgment-log 124.2 の J-8577–J-8598): 表の読みを作った。koke-ui の `InputComponent::Angle` と `Heading`(`animate/heading.rs`)、`Input.angle`、`Binding::drive(input, half_box, before)` の ANGLE の枝(段の後に `before` に一番近い 360 の倍数の代表、±1800 を越えたら 0 に一番近い代表へ戻し、それから clamp。角をまだ読んでいなければ `before` のまま rate 0)、`Binding::return_from`(戻りは宣言の値に一番近い代表から。注(2026-11-24、段 5 の改め): `spin_back` のない binding だけ。J-9045)。不感帯は `<`(POINTER 60 px/s ちょうど、PRESS 4 px ちょうどは読む)。初回の rate はどちらの源も 0、POINTER の rate の時刻は不感帯の外で最後に読んだ角の時刻。kokewm-core の `WindowMotion` の規則 `PlayRule`(`Decoration` / `Cursor`。デコレーションの再生は今の試験のとおり同じ)、`app/cursor/live.rs` の `LiveCursor`(休みと押しの revision を宣言のときに作る `LiveScenes`、押しの境、取り消し、隠れている間は再生しない、また出たときは APPEAR だけで PRESS なし)。`buttons` の 0 は 5 つのボタン(`BTN_LEFT`..`BTN_EXTRA`)で、ほかのボタンの符号は数えない。画像の組と描くかは live の木だけ休みと押しの scene の和。絵は C2 のフレームの道までは休みの形のまま(1.5 の後の注)。
- 注(2026-11-20、W-C の C3。判断は judgment-log 124.2 の J-8622–J-8634): SDK の側を作った。`CursorLive`(sealed record、`Buttons` の既定は `CursorButtons.All`)、`[Flags] CursorButtons`(Left 1、Right 2、Middle 4、Side 8、Extra 16、All はその和で wire の 0)、`Cursor.Live { get; init; }` と `CursorDecl.Live`(record のコンストラクタは変えない)、`InteractionSource.Angle`。`CursorTree.Compile(root, live)` と `CursorTree.Check(root, live)` が表の `INVALID` を koke-policy と同じ文で断る(`CursorLiveTests` が koke-policy のソースの文と照らす)。根の大きさの断りは SDK だけの文「a live cursor's tree with a pressed style that changes the root's width or height」で、根の pressed の style の幅か高さが基の style と違えば断る(SDK の節点は pressed の大きさを作れないので、組んだ木の検べ)。live は木の後に `init` で付くので、live の検べは `Live` の `init`、休みの木の ANGLE は `PolicyBuilder.Cursors` で断る(REPLACE の描かない木と同じ時)。デコレーションの ANGLE は `Resolver.Root`、効果の binding の ANGLE は `EffectRecorder` が断る(J-8512 のとおり効果に ANGLE を入れない)。画像の look の `Live` は `InvalidOperationException`。
- 注(2026-11-24、段 5 の改め、C2。判断は judgment-log 132.3 の J-9043–J-9046、J-9050–J-9052、J-9065): 追いと戻りを作った(1.1 の C1 の注の「C2 で入れる」)。koke-ui の新しい `animate/bound.rs`(`Binding::chase`、`going_back`、`takes_over`、`chases`、`Ending`)と `motion.rs` の `SpinBack`。kokewm-core の `WindowMotion` は結ぶだけで、binding ごとの追い、描く値(追い、受け継いだ戻り、読みの順)、入力の後の受け継ぎと角の保持と追いの始め直しを持つ。(1) 追い: 読む値が変わる入力ごとに、その入力の時刻から、その時に描いていた値(角は読みに一番近い回りへ 360 の倍数で動かす)から始め直す。時の追いは速さを持たずに曲線の始めから(ADR-031 決定 35 の割り込みと違う)、ばねは描いていた速さを持つ。読む値が変わらない入力(押しの revision の差し替え、不感帯の内の動き)は追いを続けさせ、読みに着いて止まった追いはフレームを求めない。描きは時刻だけの関数(J-8433、J-8436)。(2) 戻り: `spin_back` があれば、放しも取り消しも、再宣言で binding が外れたときも(描いた binding の `spin_back`)、描いていた値から回りを全部持って、速さなしに、`duration_ms` + 1 度ごとの ms(四捨五入、5000 ms まで。1.6)の時の曲線で戻る。なければ宣言の値に一番近い回りから性質のばねで、放しは描いていた値の速さで、取り消しは止まって。(3) 受け継ぎ: `chase` か `spin_back` がある binding は、源がまた on になっても戻りを消さず、源が角を読むまで戻りを描く。最初の角は戻りのその時の値の近くへほどき、追いはそこから。角を読む前に放せば、今の所から新しい長さでまた戻る。POINTER の追いは、取り消しの後にポインタが戻っても、速さが 60 px/s を越えて最初の角を読むまで戻りを描く(J-9065)。どれもない binding は今のまま。(4) 追いは binding の持ち分で、動く値の予算を取らず、着くまでフレームを求める(L2 `live_frame_tests` の 2 本。headless)。契約の面と記述子は変えていない。
- 注(2026-11-24、段 5 の改め、C3。判断は judgment-log 132.4 の J-9053、J-9054、J-9059): SDK の側を作った。`InteractionValue.Chase(UiAnimation)` と `InteractionValue.SpinBack(UiAnimation timed, double millisecondsPerDegree = 0)`(`.Map`、`.Clamp`、`.Rubber` と同じ形で、段の前でも後でも同じ。どれも最後のものを持つ)、record の init の `UiBinding.Chase`(`UiAnimation?`)、`SpinBack`(`UiAnimation.Timed?`)、`SpinBackMillisecondsPerDegree`(float)。`Resolver` が binding に写し、ホストの `WireMapping` が wire に書く(`spin_back` は時の動きの長さと曲線だけの `AnimationSpec`)。動詞は角でない値の追いと戻り、ポインタの角の戻りを、その場で kokeWM の文(`InvalidOperationException`)で断り、それから引数を見る(時の動きでない戻りは `ArgumentException`、NaN と無限と負の ms は `ArgumentOutOfRangeException`。10 を越える ms は kokeWM が clamp)。`CursorTree.Check` は生の木の `Turning` の 3 つを、角の規則と live の木の規則の後に、休みの木にも当てる(kokeWM と同じ順と文。数は読まない)。動詞が先に断るので、2 つの規則を同時に破る binding(live の木の POINTER の X の追いなど)は動詞の文で断られ、kokeWM が先に言うのは木の規則(どちらも断る)。`Easing.OutQuint` は osu!framework の `1 − (1 − t)⁵` の 64 値の表になった(前は cubic-bezier の当てはめ。OutQuint の track はどれも変わりの最大 1.13% ずれ、osu! に近づく)。wire の見本 `cursor-turning`(4 章)。`SdkApi/records-5.txt` は変わらない(init のプロパティだけ)。

### 1.5 検べと断り

| 断り | 種類と理由 | 層 |
|---|---|---|
| 文字の影が 5 個以上、値が NaN か無限 | `DeclarationsRefused(UI, INVALID)`(`InvalidUi::TooManyTextShadows`、`NotFinite`) | `KP/ui/check.rs`、`crates/koke-ui/src/tree.rs`、SDK の `Resolver` |
| ANGLE の binding がデコレーション(`UiDeclare`、`UiPatch`)と live でないカーソルの木にある | `DeclarationsRefused(UI か CURSOR, INVALID)`(`InvalidUi::Angle`) | `KP/ui/check.rs`(K1) |
| 効果の binding(`EffectBinding`)の ANGLE | `DeclarationsRefused(EFFECT, INVALID)`(`InvalidEffect::Binding(InvalidUi::Angle)`)。`DeclareEffect` の版は 4 のまま(版で門をしない。どの版の接続でも `INVALID`。K1) | `KP/effect.rs` |
| live の木の 1.4 の `INVALID`、`buttons` の知らないビット、画像の look の `live` | `DeclarationsRefused(CURSOR, INVALID)`(`InvalidUi::LiveCursor`、`InvalidUi::Angle`、`CursorRefusal::LiveButtons`、`CursorRefusal::LiveImage`) | `KP/cursor.rs` の表、`ui::check::cursor_tree(root, live)`、SDK の `CursorTree.Compile(root, live: true)` |
| `drop` が GROUP の `for_each` の型紙でない、源が `GROUP_GRID` でない(`GROUP_ROW` も断る。J-8442)、`drop` が 2 つ以上、`OverviewDrag` と `drop` が同じモード、`drop` の動作が `send_window { dragged, to_under_pointer }` でない(`follow` は許す)、`dragged` が `drop` の外、`under_pointer` か `to_under_pointer` か `to_chosen` が GROUP でない源のモード、`chosen` が窓の源でない、`to_number` が 1..=64 の外、`window` か `to` がない、ドラッグの放し(`on_release`)の `send_window`(K1) | `DeclarationsRefused(OVERVIEW, INVALID)`(`InvalidOverview::Drop`、`InvalidOverview::Send`)、`declared_id` でそのモードだけ。前の宣言を保つ(ADR-032 決定 16) | `KP/overview.rs`(形も組も。宣言だけで決まるので 1 つの層で断る。K1)。`KC/app/overview/modes/contract.rs` は読み戻した写しのために放しの送りをもう一度断る(`Unmapped::ReleaseSends`) |
| `to_direction` が UNSPECIFIED か知らない値 | wire の誤り(`BadEnum`。枠ごと捨てる。K1) | `KP/wire/convert/overview.rs` |
| binding の `chase`、`spin_back`、`spin_back_ms_per_degree` が規則の外: ANGLE でない binding の `chase` か `spin_back`、POINTER の ANGLE の `spin_back`、`spin_back` なしの 0 でない ms(段 5 の改め) | `DeclarationsRefused(UI か CURSOR, INVALID)`(`InvalidUi::Turning`。文は「a binding with a chase or a spin back but no angle」、「a binding with a spin back of the pointer's angle」、「a binding with milliseconds per degree but no spin back」)。規則は木の種類の規則(ANGLE、live の木)の後、3 つの数(NaN と無限は `NotFinite`、clamp は 1.6)の前(J-9064) | `KP/ui/check.rs`、SDK の `CursorTree`(C3) |
| 作り直しの入力(`rebuild_on.atoms`)の `CAPTURED`(2026-11-27 の改め) | `DeclarationsRefused(UI, INVALID)`(`InvalidUi::CapturedRebuilt`。文は「the captured state is never a rebuild input」)。空間には置ける。SDK は作り直しへ動かさず、その宣言で偽に固める(2 章の後の注。144.4 の J-11597、J-11600) | `KP/ui/check.rs` |
| `CAPTURED` または `HAS_ICON` に依る insets の場合 | 前からの `InvalidUi::InsetsOnOtherAtoms`(窓の状態でない原子。変えていない。L0 `an_insets_case_on_a_stage_5_atom_is_refused` で留めた)。SDK の `Insets` が `Captured` を読むと、段に依らず宣言のときの例外(`DecorationException`) | `KP/ui/check.rs`、SDK の `Evaluation` |
| `window_app_icon` に子がある、または静的・live カーソルの木にある | デコレーションの葉には `ChildrenOfLeaf`、カーソルでは `CURSOR, INVALID` | `KP/ui/check.rs`。カーソルに状態空間を渡す欄はない |
| 版 4 以下の接続の段 5 の部分 | `NotInVersion`(`KP/check.rs` の `version`)。種類ごとに 1 回 WARN、切らない | `Command::version`(中身で: 2 章の後の注) |

- 注(2026-11-24、段 5 の改め。judgment-log 132.2 の J-9047): `UiNode::needs` は `chase`、`spin_back`、0 でない `spin_back_ms_per_degree`(NaN も)を持つ binding を版 5 に数える(`UiBinding::needs`)ので、版 4 以下の接続は休みのカーソルのそれも `NotInVersion` で断る(live のカーソルは `live` で前から版 5)。
- 注(2026-11-20、K1): 段 K は 3 つの機能の振る舞いを作らない。段 5 の宣言は受けて検べ、koke-policy の型と宣言の組と写しで運ぶが、kokeWM はまだ描かず再生せず送らない: `KC/app/ui/convert.rs` は文字の影、`TEXT_SHADOWS` の動き、`TEXT_SHADOW_MIX` と ANGLE の binding を koke-ui に渡さない(W-T、W-C が入れる)、`KC/app/overview/modes/contract.rs` は `drop` と送りの入力をモードの入力にしない(W-O が入れる)、live のカーソルは段 3 の読みのとおり休みの形で描かれる(W-C が再生する)。
- 注(2026-11-20、W-T の T1。判断は judgment-log 124.1 の J-8528–J-8539): 文字の影の下の層を作った。koke-text の `shadow.rs`(被覆を spread だけ膨らませ、ぼかした影のマスクにする。`RasterPaint::Shadow(ShadowSpec)`、鍵は形、尺度、subpixel、半径、spread で色、ずれ、blend を持たない。ラスタの上限を越えるマスクは `RasterError::PastBounds` で作らず数える)、koke-ui の `TextShadow`(継承する文字の項目、4 個まで、範囲は 1.6 のとおり clamp)、描く順(縁の後、文字の前。文字のノードの空でない文字の下だけ)、kokewm-core の再生の channel(`TEXT_SHADOWS` は色とずれ、半径と spread はすぐ。`TEXT_SHADOW_MIX`)。上の K1 の「`KC/app/ui/convert.rs` は文字の影を koke-ui に渡さない」は T2(app の溜めの層と描き)まで残す。普段使いの見た目は変わらない。
- 注(2026-11-20、W-T の T2。判断は judgment-log 124.1 の J-8540–J-8553): app の側を作った。`KC/app/ui/convert.rs` は文字の影、`TEXT_SHADOWS` の動き、`TEXT_SHADOW_MIX` の binding を koke-ui に渡す(K1 の止めを外した。ANGLE は W-C まで止めたまま)。文字の溜めの持ち手に層(`TextLayer::Glyphs`、`Shadow(i)`)を足し、層ごとに slot。影は、その被覆(走りの文字、スタイル、フォントの世代、切り。幅に収まる走りは幅のない形の鍵で読むので、worker が別の id を付けても同じ)と尺度と subpixel が今見せている文字と同じで、全部が上がったものだけを描く(J-8428、J-8541)。層は今か消えていく revision の look に要る間だけ持ち(J-8429)、放した層の slot は worker で取り消す。描きは `elements/ui.rs` の平面(位置は文字の起点 − マスク自身の余白 + ずれ、tint は影の色の premultiplied、normal でない blend は `Blended`)、`shadow_reach` に文字の影、census に `gpu.image.ui_text_shadow`、`ui.text.shadow_raster_bytes`、`ui.text.shadow_work_bytes`、`kokectl debug ui` に `text_shadows_dropped`。非常の枠は描かない。UI の写しは段 K のまま(L2 で段 3 の凍った記述子で読み、影のない同じ木になることを確かめた)。既定のパッケージは影を宣言しない(Q1 の勧め)ので、普段使いの見た目は変わらない。
- 注(2026-11-20、W-T の T3。判断は judgment-log 124.1 の J-8554–J-8566): C# の SDK を作った。`UiStyle.TextShadows`(`UiList<UiTextShadow>?`、`Blend` の後の最後の項目)、record `UiTextShadow`(`Color`、`Radius`、`OffsetX`、`OffsetY`、`Spread`、`Blend`)、`TextShadow.Of`/`Drop`/`Glow`(ADD)/`Outline`(半径 0、spread = 太さ)、`Element.TextShadows`(子の文字にも継承)と `MixTextShadows`(`TEXT_SHADOW_MIX`)、`Prop.TextShadows`、`StyleField.TextShadows`、`Resolver` の 4 個の検べ(`DecorationException`。箱の影の 4 個とは別に数える)、ホストの `WireMapping.Ui` の写し。`records-5.txt` の差は `UiTextShadow()` の 1 行だけ。見本 `policy/samples/ui-text-shadow`(題の光、app id の縁取り、ポインタで金色への mix)。既定のパッケージは段 5 でも ui-declare-default とバイトで同じ(Q1 の勧め)。L1 は `TextShadowTests`、`UiTextShadowSampleTests`(段 4 の接続では影と動きと mix を外し WARN 1 回)。L3 は `app::headless::gpu_tests::text_shadows`、e2e は `nested_text_shadow::nested_text_shadow_sample`(`E2E_SMOKE`)で、書いたが Q38 の答えまで回していない。
- 注(2026-11-20、W-T の見直しの直し。判断は judgment-log 124.1 の J-8569–J-8576): 表の外の振る舞いを 1 つ足した。影の作業領域(マスクの間に 1 MiB まで持ち回す。J-8466)は、worker が求めなしに `WorkerLimits::shadow_work_idle`(10 秒)待つと全部放し、census の `ui.text.shadow_work_bytes` も消える(J-8570)。ほかは試験の留めと文の直し(上の `blend` の行の留める試験、`koke_ui::limits` が契約の文字の影の上限 4 つを写すことを kokewm-core の L0 で留める。J-8569、J-8571–J-8575)。契約の面は変わらない。
- 注(2026-11-20、W-C の C1): ANGLE の binding は koke-ui に渡る(`convert::component`。効果の写像は ANGLE を除くまま)。live のカーソルは入力で再生する(押し、放し、取り消し、ポインタ、出たときと隠れたとき)が、出力に描く絵は C2(外接矩形のラスタ、live の絵の溜め、フレームの道)までは休みの形のまま。
- 注(2026-11-20、W-C の C2。判断は judgment-log 124.2 の J-8599–J-8621): 出力は live のカーソルをフレームの目標時刻の scene で描く(`State::scene_cursor_decoration_at`。出力ごとに副作用なく評価)。ラスタは worker で 1 フレーム遅れ(`KC/app/cursor/raster.rs`、スレッド `koke-cursor-raster`)、絵の溜めは (カーソル, 尺度) ごとに直近 2 枚を scene の品目で引く(`KC/app/cursor/pictures.rs`)。尺度の最初の 1 枚だけは主のループで描く(静止の木の今の形と同じ。J-8605)。断りの表は変えない(live の木のノードの上限は 1.6 の注)。C1 の入力の結線の止まり(Smithay がポインタの錠の中から既定の形を求めたときに live カーソルがポインタの位置を読み、Mod+ドラッグやクライアントの面を出る動きで待ち続けた)を直した: 求めは印だけにし、Smithay がポインタもキーボードも持たない所(入力の後、クライアントの要求の後、押しの境、フレーム)で追う(J-8617)。

### 1.6 契約の固定の値(案。推論)

| もの | 値 | 出どころ | 見直す時 | 留める試験(案) |
|---|---|---|---|---|
| 文字の影の数 | 4 | RT、`MAX_SHADOWS` と同じ | — | L0 koke-policy の「5 個で `TooManyTextShadows`」 |
| 文字の影の半径 | 0..=64 論理 px | RK と RT の間(J-8403)、P0-T(J-8463) | 注(2026-11-20): P0-T が測って 64 を勧め(J-8463)、W-T の T1 が 0..=32 から 0..=64 にした(J-8522、J-8528) | L0 koke-policy の clamp の表(64 と 64.5、32.5 はそのまま) |
| 文字の影の spread | 0..=16 論理 px | RT | P0-T。注(2026-11-20): 測った。spread 16 の最悪もマスクの上限の内なので 16 のまま(J-8465) | 同上(16 と 16.5) |
| 文字の影のずれ | -64..=64 論理 px | RK(J-8403) | — | 同上(±64 と ±64.5) |
| ANGLE の不感帯 | POINTER 60 px/s、PRESS 4 論理 px | RC、RK(推論) | S13 の手触り(R の前。J-8408) | L0 koke-ui の `Heading` の「境の内で角を保つ、境の外で読む」(59 と 61 px/s、3.9 と 4.1 px)。注(2026-11-20、W-C の C1): 作った。定数は `koke_ui::limits::ANGLE_DEAD_SPEED`、`ANGLE_DEAD_OFFSET`、試験は `animate::heading::tests::inside_the_dead_zone_the_angle_before_stays_still` |
| ANGLE の戻し | 段を通した後の値が ±3240 度(9 回り)を越えたら 360 の倍数で戻す(clamp の前。J-8433。2026-11-24 の段 5 の改めで ±1800 から: 回りを持つ戻りのため。J-9050) | RC、CXP1-5、A(J-9050) | S13 の手触りの後、R(J-8408) | L0 koke-ui の「±3240 の戻しの前後で連続」。注(2026-11-20、W-C の C1): 作った。戻す先は 0 に一番近い代表(−180..=180。124.2 の J-8578)、定数は `koke_ui::limits::MAX_UNWOUND_ANGLE`、試験は `animate::heading::tests::past_1800_the_value_winds_back_by_whole_turns`。注(2026-11-24、段 5 の改め): 定数は 3240、試験は名を `past_the_unwound_cap_the_value_winds_back_by_whole_turns` に変えて 3240 を見る(J-9050) |
| binding の追いと戻りの数(段 5 の改め) | `chase` はノードの動きと同じ(ばねの response 0.05..=5 秒、damping fraction 0.1..=2、時の長さ 5000 ms まで)、`spin_back` の長さ 5000 ms まで、`spin_back_ms_per_degree` 0..=10(`KP/ui/limits.rs` の `MAX_SPIN_BACK_MS_PER_DEGREE`)。NaN と無限は `NotFinite`。曲線の 1 より上の表の値はそのまま | A(J-9049) | — | L0 koke-policy の `a_chase_and_a_spin_back_are_clamped`(ばね 0.01/3 → 0.05/2、9000 → 5000 ms、12 → 10、−1 → 0) |
| binding の戻りの長さ(段 5 の改め) | `duration_ms` + `spin_back_ms_per_degree` × 戻る角(四捨五入)ms、koke-ui の時の動きの上限 5000 ms(`koke_ui::limits::MAX_SEGMENT_MS`)まで。200 ms と 400/960 ms/° なら 360°、1080°、1800°、3240° で 350、650、950、1550 ms | A(J-9045) | — | L0 koke-ui の `animate::bound::tests::a_spin_back_lasts_its_duration_and_its_milliseconds_per_degree_up_to_the_cap`(その 4 つと、10 ms/° の 3240° が 5000 ms) |
| `buttons` のビット | 0 LEFT、1 RIGHT、2 MIDDLE、3 SIDE、4 EXTRA、0 は全部 | RC(J-8406) | — | L0 koke-policy の表(0x20 の断り)、L2 の「左だけの組は右を無視」 |
| 持ち上げの距離 | 8 論理 px | RO(推論。J-8414) | S13 | L0 の押しの状態機械(7.9 px の放しはクリック、8.1 px で持ち上げ) |

- 注(2026-11-20、W-C の C2。124.2 の J-8599、J-8600、J-8601): live の木のノードの上限は今の 64(`ui::limits::MAX_CURSOR_NODES`。段 3 で凍った値で、live の木にも効く。C1 の J-8590)のまま決めた。主のループに残る scene は koke-ui の `UiScene::new` そのもので、P0-C1 が release で測った塗りと縁の 64 ノードの 19–24 µs(p99 ≤ 59 µs)が上限の内の最悪で、J-8410 の 100 µs に入る。新しい断りも表の値の足しもない。外接矩形の歩き(品目の箱を自分の空間で `0.5 / stretch` 広げて写し、1 画素広げる。角が有限でなければキャンバス全部)と絵のバイトの丸め(f32 の積に f64 で 0.5 を足す。f32 で足すと 0.49999997 が 1 になる値がある)は `KC/app/cursor/look.rs`、L0 は `look::tests` の golden(静止、回転、一様でない拡大、非整数の位置、尺度 4 つで全画素の歩きとバイトで同じ)。
- 注(2026-11-20、P0-T と P0-C1。数は測った、決めは推論。`docs/research/evidence/m8-p0/`): 契約の値のほかに kokeWM が持つ上限。文字の影のマスクは文字のラスタと同じ 1 辺 8192、4 M 画素で、越えた影は落として数える(上限の内の最悪は release の中央値 42–54 ms、session の版で 61–74 ms。既知の際。J-8465)。影の作業領域は 1 枚 16 MiB まで、マスクの間に持ち回すのは 1 MiB まで(J-8466)。live カーソルのラスタは worker で 1 フレーム遅れにし、1 フレームの画素·品目の上限は置かない((カーソル, 尺度) ごとに求めの枠 1 つ、最新が勝ち、間引きを数える。J-8468、J-8470)。live の木のノードの上限(P0-C1 の案 256)は契約の値になりうるので、W-C が決めて候補の前にこの表と 1.5 に足す(7 章の 9。J-8523)。

## 2. 段ごとの送り分け(m7-stage4-freeze 2 章に段 5 の列を足す)

kokeWM の範囲は [2, 5]、出荷のホストは [2, 5](`ProtocolVersion = 5, MinProtocolVersion = 2`)。k = 2 のまま。

| もの | 段 2、3 | 段 4 | 段 5 |
|---|---|---|---|
| `UiStyle.text_shadows`、`TEXT_SHADOWS`、`TEXT_SHADOW_MIX` | 段 2: `UiDeclare`、`UiPatch` は版 3 なので今のとおり送らない。段 3: SDK が外す(文字は影なし。種類ごとに 1 回ログ。段 4 の塗りも外す)。来れば kokeWM は `NotInVersion` | SDK が段 5 の部分だけを外す(段 4 の塗りは残る) | 送る |
| `DeclareCursor.live`、`ANGLE` | 段 2: `DeclareCursor` は版 3 なので今のとおり送らない。段 3: SDK が `live` と ANGLE の binding を外し、休みのカーソルとして送る(1 回ログ。段 4 の塗りも外す)。来れば `NotInVersion` | SDK が段 5 の部分だけを外す(段 4 の塗りは残る) | 送る |
| `send_window`、`drop` | `DeclareOverview` は版 4 なので今のとおり送らない(写しの既定の段のモードを使う。J-8438) | SDK が段 5 の入力と動作を外す(モードは残る。expo はドラッグなしで開く。1 回 WARN)。来れば `DeclareOverview` を `NotInVersion` | 送る |
| `WindowChanged.overview` | 送らない | 送らない | 送りのときに送る |
| 写しの既定の段の expo の送り | 段 2、3 のホストとホストがいない間に既定の段のモードを使う。送りは kokeWM が当てるので動き、ホストは `WindowChanged{INTERACTIVE}` で知る | ホストが自分のモードを宣言する(段 4 は `drop` を持てない) | 宣言のモード |
| 動くカーソル | 休みのカーソル(段 3 の読み) | 同左 | live を再生 |
| `PointerHover`(`Event.pointer_hover`。2026-12-05 の改め) | 送らない | 送らない | ポインタの下の窓が変わったとき、握りの終わり、迎えと戻しの言い直しで送る |
| `ActivationToken.from_press`(2026-12-06 の改め) | false にして送る | false にして送る | 作った時の事実を送る |

- C# の `TierGate.VersionOf`: `UiDeclare`、`UiPatch`、`DeclareCursor` は段 5 の部分があれば 5(なければ今の 3 か 4)、`DeclareOverview` は送りか `drop` があれば 5(なければ 4)。
- C# の `TierGate.Commands` の外しの順(J-8438。凍る送り分けの意味): **上の段から順に外し、最後に版を判定し直す**。今の `Commands` は `WithoutVersion4` の結果を判定し直さずに送るので、`WithoutVersion5` を後ろに重ねると、段 4 の接続で段 4 の塗りが外され段 5 の部分(M7 の読み手が `BadEnum` で命令ごと捨てる列挙の値、動作のない入力)が残る。形:

  ```csharp
  W.Command? c = command;
  if (version < 5 && VersionOf(c) >= 5) c = WithoutVersion5(c);
  if (c is not null && version < 4 && VersionOf(c) >= 4) c = version >= 2 ? WithoutVersion4(c) : null;
  if (c is not null && VersionOf(c) <= version) sent.Add(c);
  else { /* 今の Place、SetState、SetMinimized の版 1 の枝と、種類ごとに 1 回の WARN */ }
  ```
- Rust の `Command::version`: `UiDeclare`、`UiPatch`、`DeclareCursor` の `shader_filled` の bool を「要る段」の最大(`needs() -> u32`)に替え、`DeclareOverview` も中身で 4 か 5。
- 注(2026-11-20、K1。作った): `UiNode::needs` は、文字の影(空で在るものも)、`TEXT_SHADOWS` の動き、`TEXT_SHADOW_MIX` か ANGLE の binding があれば 5、shader の塗りがあれば 4、ほかは 3(ノードとその下の全部、基、hover、pressed、case の style)。`UiPatch` は持ち込むノードと style の最大。`DeclareCursor` は `live` があれば 5(画像の look でも。そのときは検べが `INVALID`)、なければ木の `needs`。`DeclareOverview::version` は入力の `drop`、入力の動作の `send_window`、ドラッグの放しの `send_window` のどれかで 5、ほかと忘れは 4。kokeWM の範囲は [2, 5](`KP/session.rs`)、Welcome の上限は版 4 と同じ(足さない)、`KP/tier.rs` の `outgoing` は版 4 以下で `WindowChanged.overview` を落とす。
- 注(2026-11-20、K2。作った): C# の `TierGate.VersionOf` は段 5 の部分(`CS/Koke.Policy.Host/Version5Parts.cs` の `In`)があれば 5、なければ今の 1–4 で、Rust の `Command::version` と同じ読み(ノードの基、hover、pressed、case の style の `text_shadows`(空で在るものも)、`TEXT_SHADOWS` の動き、`TEXT_SHADOW_MIX` か ANGLE の binding、`UiPatch` の `Replace`、`UpdateNode`、`Insert` のノードと `SetStyle` の style、`live` を持つ見た目のある `DeclareCursor`(画像の look でも)、`drop` の入力か `send_window` の動作かドラッグの放しの `send_window` を持つ `DeclareOverview`)。見た目のない(忘れる)`DeclareCursor` の `live` は Rust と同じく読まない(版 3。そのまま送り、M7 は知らないフィールドとして読み飛ばす)。`Version5Parts.Without` は写しを外す: style は残して `text_shadows` だけを外す(空の style が残りうる。見本 `stripped-for-tier4` のとおり)、`TEXT_SHADOWS` の動きと `TEXT_SHADOW_MIX`、ANGLE の binding はその項目ごと外し、ほかの動きと binding は順のまま残す、カーソルの `live` を外す(休みのカーソル)、概観のモードは `drop` の入力と `send_window` の動作の入力をその入力ごと外し、ほかの入力は順のまま残し、ドラッグは残して放しの `send_window` だけを外す(放しは何もしない)。ポリシーの命令そのものは変えない。`TierGate.Commands` は上の形のとおり(版 5 未満で段 5 の部分を外し、その結果が版 4 で接続が版 4 未満なら版 2 以上で `WithoutVersion4`、最後に `VersionOf` が接続の版以下のものだけを送る。版 1 の `Place`、`SetState`、`SetMinimized` の枝は前のまま)。WARN は種類ごとに 1 回で、段 5 の部分の行(`UiDeclare's parts of version 5` など)は外した命令を送るときだけ書く(命令ごと落ちる接続では落としの 1 行だけ。段 2 の `UiDeclare`、段 3 以下の `DeclareOverview`)。
- 注(2026-11-24、段 5 の改め。judgment-log 132.2 の J-9047): Rust の `UiNode::needs` は binding の `chase`、`spin_back`、0 でない `spin_back_ms_per_degree`(NaN も)を版 5 に数える(`UiBinding::needs`)。C# の `Version5Parts.OfVersion5(W.UiBinding)` も同じ読み(`Chase` か `SpinBack` が null でない、`SpinBackMsPerDegree != 0`)で、段 4 以下の接続へはその binding を丸ごと外して送る(ノードのほかの binding と命令は残る。正しく使えるのは live の ANGLE の binding だけで、それは前から丸ごと外す)。
- 注(2026-11-27、段 5 の 2 度目の改め。judgment-log 144.4 の J-11592、J-11593、J-11597–J-11599): 版の判じは木のほかに空間と作り直しの入力も読む: Rust の `UiDeclare::version` は木の `needs` と `UiDecoration::atoms_need`(`CAPTURED` は 5)の大きい方、C# の `Version5Parts.In` は `UiDeclare` の `Space.Atoms` と `RebuildOn.Atoms` の `CAPTURED` を読む。`UiPatch` は空間を持たないので変わらない。`Version5Parts.Without` は原子を外さない(マスクは組み合わせを原子の場所で数える: ADR-031 決定 31 の注)ので、外した後も段 5 の部分が残る命令は `TierGate.Fitted` がすぐ落とし(版 4 の部分の WARN は出さない)、命令の種類ごとに 1 回の WARN(`no UiDeclare`)だけを書く。SDK は段 5 より下の接続で `Captured` を偽と読み、記録しない(宣言は依らない)ので、出荷のホストは段 4 以下へ `CAPTURED` を送らない。段 5 の接続では SDK は `Captured` を空間の insets の原子のすぐ後に置き(空間の 8 に必ず入る)、作り直しへ動かさない: 期限、上限、`ClientArea` の動きで動かすところ、また作り直しの入力が満ちてほかの原子を動かせないところでは、その宣言で偽に固め(`Compiled.Fixed`)、ポリシーのログに宣言ごとに 1 回「<名>: Captured is left out of this declaration (<理由>): the window's look while shared does not change」と書く。窓の組み直しも固めた原子を偽と読む(覚え直さない)。`Insets` とカーソルの木の `Captured` は段に依らず断る。
- 2026-12-01 の段 5 の 3 度目の改めでは、Rust の `UiNode::needs` は入れ子の `window_app_icon` も版 5 に数える。`UiDeclare::version` は空間と作り直しの入力の `HAS_ICON` も読む。`UiPatch::version` は置換、更新、挿入が運ぶアイコン葉を版 5 に数える。この改めより前の読み手は新しい oneof の枝を `Missing("UiContent.kind")`、新しい列挙値を `BadEnum` として断る。版 4 以下の接続への送りには従来の形を使う。 同じ版 5 でも、この 2 要素を送るポリシーは 3 度目の改めを含む受け手と組にする。
- 注(2026-12-05、段 5 の 4 度目の改め。judgment-log 147.3 の J-12229、147.5 の J-12243): Rust の `tier::outgoing` は段 4 以下に `Event::PointerHover` を送らない(`of_version_4` は `Option<ToPolicy>` を返す)。C# の `TierGate.Hears` は段 5 より下の接続でそれを聞かない(1 回 WARN「PointerHover (from kokeWM)」。kokeWM はそこへ送らない)。ホストは門の前に事象のポインタを取る(`WireMapping.PointerOf`)ので、来れば `World.Pointer` は動く。
- 注(2026-12-06、段 5 の 5 度目の改め。judgment-log 148.3 の J-12301): Rust の `tier::outgoing` は段 4 以下への `Request::Activate` のトークンの `from_press` を false にする(`of_version_4` の `activation_of_version_4`。`from_focused`、源、モードは残す)。C# の `TierGate` は変えない(ホストから kokeWM への命令と kokeWM からの事象を門にかけ、これは kokeWM が門にかける要求のフィールド。`WindowChanged.overview` と同じ写し方)。

## 3. 宣言の組と写し

| もの | 段 5 の扱い | 古いビルドが読むと |
|---|---|---|
| 宣言の写し `<state>/declared/last-good.bin`(`KOKEDCLG`、`FORMAT = 1`) | 段が段 5 の物(`drop`、`send_window`)を持つときだけ頭を `STAGE = 5`。持たなければ今と同じ `STAGE = 4` のバイト。M8 は 4 と 5 を読み、段を写しの STAGE の版の束として検べる(`KC/app/declared_copy/tier.rs` の `Tier::check` の `stage`)(J-8418) | M7 は `STAGE = 5` を `FormatError::Stage` で丸ごと使わない(WARN 1 回)。UI の写しと非常用で始め、M7 のホストの束(約 1 秒)で宣言に戻り、段 4 の写しを書き直す。M6 は宣言の写しを読まない |
| UI の写し `<state>/ui/last-good.bin`(`KOKEUILG`、`STAGE = 3`) | 動かない `text_shadows` は書く。`TEXT_SHADOWS` の動きと `TEXT_SHADOW_MIX` の binding は外して書く(前の段に留めない。J-8452)。M8 は版 5 で検べて読む(J-8405)。非常の枠は文字の影を描かない | M6 と M7 は知らないフィールド 36 を読み飛ばし、影のない同じデコレーションを描く |
| カーソル | どちらの写しにも入らない(今のまま) | — |

- 段 4 の写しの UI の部分(J-7416、J-7536)はユーザーの B3 のまま。段 5 はそれを変えない。
- 注(2026-11-20、K1。作った): 宣言の写しは、書くときに段の `Tier::stage`(概観のモードの `DeclareOverview::version` の最大、最低 4)の最大を頭に書き(`format::Tiers.stage`)、段 5 の物がなければ M7 の金のファイル(`testdata/format-1.bin`)とバイトまで同じ。読むときは 4 と 5 を受け、段を頭の段の版の束として検べる(`Tier::check` の `stage`)。頭が 4 で段 5 の物を持つ段は `NotInVersion` で使わず、頭が 6 の写しは丸ごと使わない。UI の写しは枠にするときに(`format::as_copied`)`TEXT_SHADOWS` の動きと `TEXT_SHADOW_MIX` の binding を外し、文字の影は残す(写しの組そのものは宣言と同じ木を共有したまま)。
- 注(2026-11-27、段 5 の 2 度目の改め。judgment-log 144.4 の J-11594、J-11595): UI の写しの行に足した: 空間に `CAPTURED` を持つ宣言は、それを偽に固めて書く(`format::as_copied` の `without_atom`: 空間から外し、ノードの `present`、`cases[].when`、宣言の `insets_cases[].when` のマスクを、残りの空間の組み合わせ c が「c のその原子の場所に 0 の bit を入れた前の空間の組み合わせ」を持つときだけ持つように書き直す。原子が 1 つだけなら空間はなくなる)。写しの `FORMAT = 1` と `STAGE = 3` は変えないので、M6、M7、M8 のどのビルドも読み、共有していない見た目を描く(起動のときに残る共有はない)。共有の間だけあるノードは、どの組み合わせにもなくなる。届かないノードは刈らない。J-7416 の段 4 の塗りの規則は写す前の木で判じる: シェーダの塗りが `Captured` の枝のノードにだけある段も写さない(写しは前の段を保つ)。段を写さない道(J-7416 の先例)を採らないのは、`Captured` を読むポリシー(ユーザーの目的: J-11500)の写しが前の段に留まり続けるため、`STAGE` を上げないのは M6 と M7 のビルドが写しを丸ごと使わなくなるため。ユーザーの許し(J-11504)は値の足しのためで、この行はこの回の決め(出どころ A)。
- 注(2026-11-27、同じ改め。144.4 の J-11596): 段 4 の UI の塗りの状態の語は版 1 のまま: `koke_state.y` は段 3 の 13 の原子だけ(kokeWM の `StateSet::fill_bits`)で、`CAPTURED` は入らない(m7-stage4-freeze 1.5 の UI の塗りの ABI v1)。`Captured` の bit だけでは塗りの溜めの鍵の状態の部分は変わらない。`Captured` が選ぶシェーダ、値、ノードは前のとおり描き直す。
- 2026-12-01 の段 5 の 3 度目の改めでは、koke-ui の `WindowAppIcon` は画像と同じく固有寸法が 0 で、スタイルで領域を決める。シーンの `Part::Content` は FLIP 中の箱の中央にレイアウト時の大きさで置く。`HAS_ICON` を使った `present` で葉を外すと、横並びの後続ノードが詰まる。`HAS_ICON` は insets の条件にも UI の塗りの状態の語(`StateSet::fill_bits`)にも入らない。
- UI の写しは `STAGE = 3` のまま。合成器は `HAS_ICON` と `CAPTURED` を偽に固定してマスクを射影し、両原子を作り直しの入力から外す。`WindowAppIcon` の葉は同じ ID、位置、スタイルを持つ空の `Box` として書く。`HAS_ICON` が真のときだけ現れるアイコンは写しでは表示されない。

## 4. wire の見本(`proto/kokewm/policy/v1/testdata/tier5/`。Rust と C# が同じに読む)

| 見本(案) | 中身 | 向き | 層 |
|---|---|---|---|
| `text-shadows` | 文字の影を持つ `UiDeclare`(継承、空の打ち消し、ADD の光、縁取り)と `TEXT_SHADOWS` の動き、`TEXT_SHADOW_MIX` の binding、`UiPatch` の `SetStyle` | from_policy | Rust の `tier5_fixtures.rs`、C# の `Tier5FixtureTests` |
| `cursor-live` | `live`(左と右)の `DeclareCursor`、pressed の style、PRESS の track、POINTER の ANGLE の binding | from_policy | 同上 |
| `overview-send` | `drop` と `send_window { dragged, to_under_pointer }` を持つ expo の形、キーの形(`under_pointer` → `to_number`)、`WindowChanged{INTERACTIVE, overview}` | 両方 | 同上 |
| `stripped-for-tier4` | 上の 3 つを `TierGate` が段 4 の接続へ外した形(部分のない同じ命令) | from_policy | C# の `TierGateTests` と Rust の段 4 の読み |
| `mixed-tier4-tier5` | 段 4 の物と段 5 の物を両方持つ命令(shader の塗りと文字の影の `UiDeclare`、shader の塗りと live の `DeclareCursor`)と、段 4 の接続へ外した形(塗りが残り段 5 だけが落ちる)、段 3 の接続へ外した形(両方落ちる)(J-8438) | from_policy | C# の `TierGateTests`、Rust の段 4 と段 3 の読み |
| `unknown-enum-to-policy-tier5` | 知らない `UiProperty` 99 と UNSPECIFIED を両側が丸ごと捨てる | to_policy | 段 4 の見本 11 と同じ形 |
| `cursor-turning`(段 5 の改め。2026-11-24、judgment-log 132.4 の J-9054) | `chase` と `spin_back` と 1 度ごとの ms を持つ live の PRESS の ANGLE の binding(SDK が書く)、`chase` を持つ休みのカーソルの PRESS の X(`INVALID`。`live` なしでもそれだけで版 5)、その 2 つを段 4 の接続へ(どちらも `NotInVersion`) | from_policy | Rust の `tier5_fixtures.rs`(要約の `"turning"`)、C# の `Tier5FixtureTests` と `BindingMotionTests` |

- `.frames` は C# が `KOKE_REGEN=1` で新しい見本の試験だけを回して作り、2 回作って同じバイト、`tier3`/`tier4` の見本は変わらない。
- 注(2026-11-20、K1。下書きを作った): 表の 5 つ(`text-shadows`、`cursor-live`、`overview-send`、`stripped-for-tier4`、`mixed-tier4-tier5`)を作った。`unknown-enum-to-policy-tier5` は F で。`mixed-tier4-tier5` は 4 つの枠: 段 5 の接続に全部(版 5 ずつ)、段 4 の接続に全部(どちらも `NotInVersion` で丸ごと断る。SDK が先に外す)、段 4 へ外した形(塗りが残る。版 4 ずつ)、段 3 へ外した形(版 3 ずつ)。期待の枠ごとの `"session"` で読む版を言う。`overview-send` は `expo`(`overview-sample` のモード 1)の `drop` とキーの送り 2 つと、段 5 の `WindowChanged{INTERACTIVE, overview}`(段 4 の接続には `overview` なし)。読み手は Rust の `crates/koke-policy/tests/tier5_fixtures.rs`(期待の語は頭の doc)。K1 は C# を書かないので、下書きの `.frames` は `protoc` の記述子と python-protobuf 36.1 の `json_format` で JSON から作った(2 回作って同じバイト。作り手の台本は製品の木の外)。K2 の C# の `Tier5FixtureTests` が同じ JSON から `KOKE_REGEN=1` で作り、バイトが変わらないことを見る。
- 注(2026-11-20、K2。作った): `CS/Koke.Policy.Tests/Tier5FixtureTests.cs` が 5 つを読む: 名の一覧、JSON の枠を C# の wire で書いたバイトが `.frames` と同じで読み戻せる(`KOKE_REGEN=1` で作って 5 つとも K1 のバイトのまま。`tier3`/`tier4` には触れていない)、各命令の `TierGate.VersionOf` が期待の `versions`、`mixed-tier4-tier5` の枠 0 の命令を版 5、4、3 の接続の門に通すと枠 0、2、3(枠 1 は枠 0 と同じ命令で、外さずに送れば kokeWM が断るもの)、`text-shadows`、`cursor-live`、`overview-send` の命令を版 4 の接続の門に通すと `stripped-for-tier4`、`overview-send` の事象はどの版でもホストが聞き、SDK の窓の変わり(`Interactive`)として読む(モードを SDK に渡すのは W-O)。外しの道ごとの L1 と版の行列は `CS/Koke.Policy.Tests/TierGateVersion5Tests.cs`。
- 注(2026-11-20、W-C の C3。124.2 の J-8622): `cursor-live` は見本 `policy/samples/ui-cursor` のリングを SDK が段 5 の接続に宣言したバイトそのものに作り直した(`UiCursorSampleTests` が `KOKE_REGEN=1` で JSON を書き、`.frames` は `Tier5FixtureTests`)。K1 の下書きは SDK が書かない値(ノードの ID 1、明るさ 0、基の scale なし)を持っていた。意味(DECORATE、左と右の live、pressed の style、PRESS の track、POINTER の ANGLE の回転)は同じで、見本のリングの M6 からの見た目(28 論理 px の青、明るさ 2)とカーソルの ID 2 になった。`stripped-for-tier4` のカーソルもその外した形に替え、期待のカーソルの ID を 2 にした。
- 注(2026-11-21、F の見直しの直し。judgment-log 128.6 の J-8907–J-8910): 6 つ目の見本を `unknown-enum-from-policy-tier5` として作った。表の行の名と向き(to_policy)は、中身の `UiProperty` に合わない: `UiProperty` は `UiStyle` の動き(`UiPropertyAnimation`)の中で、ポリシーから kokeWM へしか行かない。段 5 が足す列挙の値は `UiProperty`、`UiBindTarget`、`UiInputComponent` の 3 つで(1.1–1.3)、どれもポリシーから行くメッセージの中にあり、kokeWM からポリシーへ行く列挙には値を足さない(0 章の 2)ので、to_policy の半分に段 5 の中身はない。なので中身のほうを採り、段 4 の 11a(`unknown-enum-from-policy-tier4`)の形で、向きの名を付けた(段 4 が案の 11 を向きごとの 11a、11b に分けたのと同じ読み)。3 つの枠: タイトルの動きの性質が 99(どの版にもない)と UNSPECIFIED(proto3 は 0 を書かないので wire では欠け、0 と読む)の `UiDeclare` を、kokeWM の読みが丸ごと捨てる(`BadEnum UiPropertyAnimation.property 99`、`… 0`)。同じデコレーションで性質が段 5 の `TEXT_SHADOWS`(10)のものは読み、その動きだけで版 5 の命令になる(どの style にも文字の影はない。Rust の `Command::version` と C# の `TierGate.VersionOf` が同じに読む)。C# の SDK は前の 2 つを作れないので、C# は 3 つのバイトと読み戻しと、3 つ目の版を見る。`.frames` は C# が `KOKE_REGEN=1` でこの見本の試験だけを回して作り、2 回作って同じバイト。ほかの 5 つの見本と `tier3`/`tier4` の見本は変わらない。記述子に入らないので、`tier5.binpb` の候補は変わらない。
- 注(2026-11-24、段 5 の改め、C3。judgment-log 132.4 の J-9054): 7 つ目の見本 `cursor-turning` を作った。4 つの枠: (0) SDK が段 5 の接続に宣言する live のカーソル 1(左のボタン)。リングの回転を押しの角が傾き 1 の Map で駆動し、`chase` は 120 ms の OutQuint(osu!framework の式の 64 値)、`spin_back` は 200 ms の OutElasticQuarter(1 を越える 64 値)と 400/960 ms/°。kokeWM は受ける(版 5)。(1) 休みのカーソル 2 で、リングの PRESS の X の binding が `chase` を持つ(SDK は作らないので wire の型で書いた)。`live` がなくても `UiBinding::needs` と C# の `OfVersion5` の項でそれだけで版 5 になり、段 5 の接続は `DeclarationsRefused(CURSOR, INVALID)` で断る(角でない `chase`)。(2)(3) その 2 つを段 4 の接続へ: どちらも `NotInVersion` で丸ごと断る(ホストが先に外す: `Tier5FixtureTests` の版 4 の門は ANGLE と PRESS の X の binding を丸ごと外し、2 つの命令は版 3 で残る)。(1) が 2 章の後の新しい版の項を両側で留める(確かめの段の直し: live のカーソルは `live` で前から版 5)。Rust の要約は `"turning"`(後のカーソルの、`chase`、`spin_back`、1 度ごとの ms のどれかを持つ binding ごとに、カーソルの ID、時の追いの ms、戻りの ms、1 度ごとの µs の整数)を足した。JSON は `BindingMotionTests` の書き手の試験 1 つを `KOKE_REGEN=1` で、`.frames` は `Tier5FixtureTests` のこの見本の 1 件だけを `KOKE_REGEN=1` で回して作り、2 回作って同じバイト。ほかの 6 つの見本と `tier3`/`tier4` の見本は変わらない。記述子に入らないので `tier5.binpb` は C1 のまま。
- 注(2026-12-05、段 5 の 4 度目の改め。judgment-log 147.2 の J-12215): 新しい見本は足していない。`HoverCause` は kokeWM からポリシーへ行く段 5 の最初の列挙なので、上の J-8907 の注の「kokeWM からポリシーへ行く列挙には値を足さない(0 章の 2)ので、to_policy の半分に段 5 の中身はない」はもう成り立たない。`unknown-enum-to-policy-tier5` の見本の代わりに、Rust の手で作ったバイト列の試験(`crates/koke-policy/tests/wire.rs` の `a_pointer_hover_of_an_unspecified_or_unknown_cause_is_refused`: 原因 0 と 9 は `BadEnum`)と C# の写しの試験(`KokeWmsHoverIsThePolicysEvent`: UNSPECIFIED と 99 は null)が両側の読みを留める。一番近い先例 `WindowChanged.overview`(kokeWM からホストへの事象の段 5 の部分)は見本 `overview-send` を持つが、この事象は 1 つのスキーマから両側で生成する 3 つの平らなフィールドで、見本の書き手を `KOKE_REGEN` で回すことを避けた。7 つの見本と `tier3`/`tier4` の見本は変わらない。
- 注(2026-12-06、段 5 の 5 度目の改め。judgment-log 148.2 の J-12285): 新しい見本は足していない。activation の段は期待を持たず、`from_press` は 1 つのスキーマから両側で生成する proto3 の bool 1 つで、Rust の正確なバイトの試験(`crates/koke-policy/tests/wire.rs` の `a_token_says_whether_it_was_made_with_a_click`)、proptest、互換の表、作り直した記録、C# の写しの試験(`ActivationClickTests.TheTokensPressIsMapped`)が留める(上の J-12215 の注と同じ論)。適合のベクトルは変えず、`tests/conformance/vectors.rs` は構造体のフィールド(false)だけ。7 つの見本と `tier3`/`tier4` の見本は変わらない。

## 5. 凍結と互換の試験(F)

- `proto/kokewm/policy/v1/frozen/tier5.binpb`(段 5 の凍結の候補。作り方は `frozen/README.md`: `protoc` 36.1、`--include_imports`、ソースの情報なし、`capped.sh --mem 4G --timeout 300` の下で 2 回作って同じバイト、同じ作り方で `tier4.binpb` を元のスキーマから作り直してバイトが同じ)。R の最後の凍結は今のスキーマで作り直してバイトを比べる。
- `crates/koke-policy/tests/compatibility.rs`: `the_frozen_stages_are_in_the_schema_unchanged` に `tier5`、`the_fifth_stage_keeps_the_fourth`(段 4 の記録の全部と `KEPT_FOR_LATER` が段 5 に残る)、`the_fifth_stage_s_entries_are_the_freeze_table_s`(`STAGE5_FIELDS`、`STAGE5_VALUES`。この表の 1.1–1.3)、`the_fifth_stage_holds_its_entries`、版の行列(6.1)。
- **J-7932 の直し**(段 K。J-8420): `Shapes` が列挙の reserved の範囲と名、メッセージの reserved の名を持つ。`UiStyleState` の `reserved 4` を値 4 にする変更が `a_change_that_breaks_a_stage_fails_the_check` の形で落ちる。段 1–4 の記録と今のスキーマの違いが出たら、段 5 の凍結の前に記録する。
- 注(2026-11-20、K1。作った): `Shapes` は列挙の reserved の範囲(記述子の終わりは含むので `[start, end + 1)`)と、メッセージと列挙の reserved の名を持ち、凍った段のそれが今のスキーマで予約でなくなれば落ちる。`a_change_that_breaks_a_stage_fails_the_check` に 3 つ(`UiStyleState` の 4 を値に、`UiNode` の予約の名を外す、`UiStyle` の予約の名の 1 つを外す)を足し、それぞれ直しの前に通ることを見た。**段 1–4 の記録と今のスキーマに違いは出なかった**(4 つの凍った段の記録は変えていない)。`DeclareCursor` の 7 を段 5 の `live` が取ったので、同じ試験の段 3 の番号替えの例を 7 から 8 に替えた。段 5 の下書きの試験は `the_fifth_stage_keeps_the_fourth`、`the_fifth_stage_s_entries_are_the_freeze_table_s`(今のスキーマを段 4 の記録と比べる)、版の行列 `every_host_and_kokewm_of_m2_to_m8_talk_at_the_highest_stage_they_share`(kokeWM M8 [2, 5]、ホスト (5, 2)、(5, 5))。`the_fifth_stage_holds_its_entries` と `tier5` の記録の行は `tier5.binpb` を作る F で。
- C# の `Tier5FixtureTests` と Rust の `tier5_fixtures.rs` が 4 章の見本を同じに読む。`SdkApiTests` が `records-5.txt` で前の版の record のコンストラクタが残ることを見る。注(2026-11-20、K2): `records-5.txt` は段 K の時点の record のコンストラクタ(`records-4.txt` と同じ行。段 K は SDK の API を足さない)。波が SDK の API を足したら `KOKE_REGEN=1` で書き直す。注(2026-11-20、W-C の C3): W-C が `CursorLive()` の行を足した(差はその 1 行)。 注(2026-11-24、段 5 の改め、C3。judgment-log 132.4 の J-9059): SDK は `UiBinding` の init のプロパティ 3 つと `InteractionValue` の動詞 2 つだけを足し、record のコンストラクタは変えないので、`records-5.txt` は変わらない。
- 注(2026-11-21、F の作業者 FZ。judgment-log 128.3): `tier5.binpb` を作った(頭の状態の行)。`compatibility.rs`: `the_frozen_stages_are_in_the_schema_unchanged` に `tier5`。`the_fifth_stage_keeps_the_fourth` は今のスキーマでなく段 5 の記録を見る(段 4 の記録の全部、`KEPT_FOR_LATER`、予約のまま)。今のスキーマが段 4 の記録を全部持つことは前の行の `tier4` が見る。`the_fifth_stage_holds_its_entries`(記録)は `the_fifth_stage_s_entries_are_the_freeze_table_s`(今のスキーマ)と同じ表の検べ(1.1–1.3 の入口、値、4 つの新しいメッセージ、新しい列挙なし、oneof と `optional`)を通す。`a_change_that_breaks_a_stage_fails_the_check` に段 5 の壊す変更 5 つ(`send_window` を消す、`UI_INPUT_COMPONENT_ANGLE` の番号替え、`follow` を oneof に、`buttons` の型替え、`live` の名替え。どれも段 5 の記録だけが落とし、段 4 の記録は通す)と、どの段にも通る足し 1 つ(`OverviewSend` の 9)。赤は記録のない回(新しい行の 4 本が落ちた)と、1 行の変異 4 つ(スキーマの `UiTextShadow.radius` の型替えは記録の行だけが落とし、表の検べは通る。1 行を変えたスキーマから作った記録 3 つ)。
- 注(2026-11-24、段 5 の改め。judgment-log 132.2 の J-9055、132.5 の J-9060): `tier5.binpb` を作り直した(頭の状態の行)。`compatibility.rs`: `STAGE5_FIELDS` に `UiBinding` の 6、7、8、oneof と presence の表に 3 つ(どれも oneof の外、`optional` なし)、`stage5_breaking` に `spin_back_ms_per_degree` の float → double を足した。足しの前は表の 2 つの試験と breaking の試験が落ち、スキーマを足した後も、候補を作り直すまで記録の試験と breaking の行が落ちた。`STAGE5_MESSAGES` と `STAGE5_VALUES` は変えない。
- 注(2026-12-05、段 5 の 4 度目の改め。judgment-log 147.3 の J-12226、J-12230、147.5 の J-12245): `tier5.binpb` を作り直した(頭の状態の行。47,371 バイト)。作ったのは `target/m8/cx/tools/run.sh` の下(`capped.sh --mem 16G --timeout 3600`。上の `--mem 4G --timeout 300` ではない。バイトは上限によらない)。作り方の確かめに `tier4.binpb` を 951a01dc の `policy.proto` から、釣り合いの確かめに前の候補を 43281455 の `policy.proto` から作り、どちらもバイトまで同じ。`compatibility.rs` の言葉が変わった: 前の注の「4 つの新しいメッセージ、新しい列挙なし」は今は 5 つの新しいメッセージ(`STAGE5_MESSAGES` に `PointerHover`)と新しい列挙 `HoverCause`(`STAGE5_ENUMS`: 新しい列挙はこれだけで、どれも表の値だけを持つ。`table_values` は段 4 の列挙だけに絞る)。`STAGE5_FIELDS` に 4 行(`Event` の 16 と `PointerHover` の 1–3)、`STAGE5_VALUES` に `HoverCause` の 0–3、oneof の行、`stage5_breaking` に 2 つ(`pointer_hover` を消す、`HOVER_CAUSE_MOTION_UNFOCUSED` の番号替え。どちらも段 5 の記録だけが落とす)。`records-5.txt` は `Event+PointerHover` の 1 行を手で足した(`KOKE_REGEN` なし。`SdkApiTests` は古い行が残ることだけを見る)。`KokeSdkApi` は 5 のまま。
- 注(2026-12-06、段 5 の 5 度目の改め。judgment-log 148.3 の J-12302): `tier5.binpb` を作り直した(頭の状態の行。47,402 バイト、`19d5d9b0…1c35`)。作ったのは `target/m8/cx/tools/run.sh` の下(`capped.sh --mem 16G --timeout 3600`)。作り方の確かめに `tier4.binpb` を 951a01dc の `policy.proto` から、釣り合いの確かめに前の候補を f55ad6f0 の `policy.proto` から作り、どちらもバイトまで同じ。`compatibility.rs`: `STAGE5_FIELDS` に `("ActivationToken", 2, "from_press", "")`(段 1 のメッセージのフィールド)、oneof の表に 1 つ(oneof の外)、`stage5_breaking` に `from_press` の型替え(bool → uint32。段 4 はフィールド 2 を持たないので段 5 の記録だけが落とす)。新しいメッセージと列挙はない。`records-5.txt` は変えていない(SDK の足しは init の性質で、`SdkApiTests` は構築子だけを見る)。`KokeSdkApi` は 5 のまま。

## 6. 互換の行列(F。m7-stage4-freeze 6 章に M8 の列を足す)

### 6.1 段の選び

| ホスト(Hello の最大、最小) \ kokeWM | M6([2, 3]) | M7([2, 4]) | M8([2, 5]) |
|---|---|---|---|
| M4–M5b(2、1) | 2 | 2 | 2 |
| M6(3、2) | 3 | 3 | 3 |
| M7 の出荷(4、2) | 3 | 4 | 4 |
| M8 の出荷(5、2) | 3 | 4 | 5 |
| 段 5 だけ(5、5) | 断る | 断る | 5 |

- 試験: `compatibility.rs` の版の行列(`every_host_and_kokewm_of_m2_to_m8_talk_at_the_highest_stage_they_share`。名は案)。(4, 3) の Hello も今のまま留める。C# の側(K2): `SessionTests.TheHostSpeaksVersions2To5` と `TheShippedHostMeetsEachKokeWmAtTheStageItWelcomes`(出荷のホストの Hello (5, 2)、Welcome 2–5 でその段で始まり、1 と 6 で Hello の後に切る)、`HostTests` の `KOKE_POLICY_HIGHEST_VERSION`(5 を受け、6 を断る)。kokeWM の側の `the_csharp_default_host_serves_a_session`(`check-cs.sh` が回す)は Welcome 5。

### 6.2 行列の e2e と L2

| 行 | 試験(案) | 層 |
|---|---|---|
| (i) 段 4 のホスト(M7 の SDK)× M8 の合成器 | `nested_tier4_host_on_tier5_compositor`: 文字は影なし(段 4 のホストは送れない)、カーソルは休み、expo は送りなし、`WindowChanged` に `overview` なし。state の始めごと(空、M6 の写しだけ、正常な段 4、正常な段 5、壊れた写し) | e2e と L2(`tier5_matrix`) |
| (ii) M8 のホスト × M7 の合成器(9764574a のビルド。`scripts/tier4-subject.sh`) | `nested_tier5_host_on_tier4_compositor`: Welcome 4、ホストの log に段 5 の部分を外した 1 回のログ、デコレーション、カーソル、expo は丸ごと残る | e2e(full の `#[ignore]`) |
| (iii) 段 5 → 4 → 5 の差し替え | `nested_tier_switch_5_4_5`: 段 4 の Welcome で段 5 の部分が消え、段 5 でまた宣言。開いている段 5 のモードは開いた時の宣言のまま続き(今の規則: `overview_downgraded` は版 4 未満だけ)、その間の送りは段 4 のホストに `overview` なしの `WindowChanged{INTERACTIVE}` で知らされる。次に開く時から段 4 の宣言(J-8439) | e2e と L2 |
| (iv) 段 3 のホスト × M8 の合成器 | 写しの既定の段の expo で送れ、ホストは `WindowChanged{INTERACTIVE}` だけを受ける。M6 の SDK(m3 の c9698c24)の `GroupWorkspaces` の follower を通して、tag の `ws=` が送り先の `Group` と合う(m3 の `PolicyBuilder.Notify` が事象ごとに `Follow` → `Tag` を呼ぶことは読んで確かめた。J-8451)。送りの同意は既定のパッケージの宣言による(J-8413) | L2 |
| (v) M8 → M7 → M8 のロールバックの往復 | `nested_m8_m7_m8_round_trip`: 写しの STAGE 4/5、UI の写しの影が M7 で落ちて M8 で戻る | e2e(full) |
| (v') 利用者のポリシーの往復 | `nested_m8_m7_m8_round_trip_with_the_users_policy` と `nested_m8_m6_m8_round_trip_with_the_users_policy`(名は案。M7 の J-7661 の形): 同じ旧い API の利用者のソース、state、cache を各版の launcher で通す。別に、SDK 5 の API を使うソースが M7 で前の世代か既定のポリシーになり、M8 へ戻すと元に戻る(J-8443) | e2e(full) |
| (vi) M8 → m3 → M8 | M7 の `nested_m7_m6_m7_round_trip` の形。M6 は宣言の写しを読まず、UI の写しのフィールド 36 を読み飛ばす | e2e(full) |
| 登録 | 新しい full の e2e は `scripts/e2e-tiers.sh` の `E2E_FULL_IGNORED` と subject の環境変数に登録する。`scripts/tier4-subject.sh` は 9764574a の合成器と C# launcher を `tier3-subject.sh` と同じ形で作る。L2 の `tier5_matrix` の接続に段 2 のホストを入れる(J-8443)。`check-gpu.sh` の full の段が `tier4-subject.sh` を呼び `KOKEWM_E2E_TIER4_BIN`、`KOKEWM_E2E_TIER4_CS` を渡す。3 つの機能の e2e は `E2E_SMOKE` に、行列と往復は full だけ。m7 が `main` にマージされたら subject の固定をマージの先へ替える(J-8453)。注(2026-11-20、W-C の C3): `nested_cursor_live::nested_cursor_live`(見本のリングが押しでつぶれて放しで戻る)を `E2E_SMOKE` に足した(書いてコンパイルした。GPU の回で回す) | F |
| 段 4 以下の接続に段 5 の事象のフィールドを送らない | `app::policy::tests::tier5::*`(`WindowChanged.overview` の落とし、`NotInVersion` の 1 回 WARN) | L2 |
| 段 4 以下の接続にホバーの知らせを送らない(2026-12-05 の改め) | `app::policy::tests::tier5_hover::a_session_of_version_4_is_told_no_hover`(版 4 は迎えでも後でも聞かない)、koke-policy の `tier::tests::a_pointer_hover_goes_to_version_5_alone`、C# の `PointerHoverTests.OnlyASessionOfStage5HearsAHover`。ほかの `tier5_hover`(版 5 の迎えの後の言い直し、手渡しの間は聞かず戻しで言い直す)と `app::input::hover_tests`(FloatingPolicy の道)は版の門でなく知らせそのものを留める(2026-12-05、直しの段。judgment-log 147.7 の J-12255) | L2、L1 |
| 段 4 以下の接続にトークンの押しを言わない(2026-12-06 の改め) | koke-policy の `tier::tests::a_tokens_press_goes_to_version_5_alone`、`app::policy::tests::tier5_activation::a_session_of_version_4_is_not_told_the_press`(版 4 のホストは mako の形のクリックでも false を聞く)、C# の `ActivationClickTests.WithoutThePressTheRuleIsFromFocused` | L0、L2、L1 |

注(2026-11-21、F の 1 つ目。judgment-log 128.1): (i) は M7 の本物のホスト(91e659a6 の C# の既定のホスト)で e2e `nested_stages_tier5::nested_tier4_host_on_tier5_compositor`(state の始め 5 つ。段 5 の写しは段 4 のホストの束で段 4 の写しに書き直される。J-8838)。(ii) は e2e `nested_stages_tier5::nested_tier5_host_on_tier4_compositor`(出荷のホスト、カーソルの見本、文字の影の見本の 3 つの回。J-8839)。(iii) は e2e `nested_stages_tier5::nested_tier_switch_5_4_5`(J-8840)。(iv) は L2 でなく e2e `nested_stages_tier5::nested_m6_host_follows_a_send_in_the_copy_s_expo`(m3 の既定のホスト。tag は e2e から読めず、J-8451 の読みのまま。事象の中身は L2 の J-8695 の行が留める。J-8841、J-8842)。登録: `scripts/tier4-subject.sh` は 91e659a6 を固定(9764574a でない。J-8833)、`check-gpu.sh` の full の段が呼んで `KOKEWM_E2E_TIER4_BIN`、`KOKEWM_E2E_TIER4_CS` を渡す(J-8835)。(i)、(ii)、(iv) は `E2E_FULL_IGNORED`、(iii) は `E2E_FULL`(J-8845)。`tier5_matrix` の L2 と (v)、(v')、(vi) はまだ。

注(2026-11-21、F の 2 つ目。judgment-log 128.2): (iii) に L2 `app::policy::tests::tier5_overview_send::a_lift_goes_on_through_a_switch_to_a_host_of_the_fourth_stage_which_is_told_without_the_mode` を足した(持ち上げの途中で段 4 のホストに替わってもモードと持ち上げが続き、送りはモードなしで知らされる。J-8857)。(v) は e2e `nested_rollback_tier5::nested_m8_m7_m8_round_trip`(M7 はホストなしで段 5 の宣言の写しを丸ごと断り、UI の写しの文字の影を描かず、どちらの写しも変えない。M8 は自分の写しで始め、影が戻る。J-8851)。(v') は `nested_rollback_tier5::nested_m8_m7_m8_round_trip_with_the_users_policy`(M7 が段 4 の写しを書き、M8 が読む。J-8853)と、SDK 5 の源の `nested_rollback_tier5::nested_m8_m7_m8_round_trip_with_an_sdk5_source`(M7 の launcher はコンパイルできず組み込みの既定のポリシー、M8 は溜めから最後の良いものとしてすぐ回す。J-8855)。M8 → m3 → M8 の利用者のポリシーは前からの `nested_effects_source::nested_m7_m6_m7_round_trip_with_the_users_policy`(J-8854)。(vi) は `nested_rollback_tier5::nested_m8_m6_m8_round_trip`(UI の写しの番号 36)と前からの `nested_effects_source::nested_m7_m6_m7_round_trip`(宣言の写し。J-8852)。どれも `E2E_FULL_IGNORED`(J-8856)。`tier5_matrix` の L2 はまだ。

注(2026-11-21、F の作業者 FZ。judgment-log 128.3): L2 `app::policy::tests::tier5_matrix` を入れた(`tier4_matrix` の形)。始めは 5 つ(空、M6 の写しだけ、正常な段 4 の写し、正常な段 5 の写し(既定のパッケージの expo の落としと、文字の影のあるデコレーションの UI の写し)、壊れた段 5 の写し)、接続は 6 つ(ホストなし、段 2、段 3、段 4、段 5、既定のパッケージを宣言しない段 5)。升目は `tier4_matrix` の見るものに、expo の中で窓を 1 つ目のワークスペースのタイルから 3 つ目へ運んだ結果(送らない、送る、ホストに知らせる形: モードなしかモードつきか)と、ポリシーの UI の段 5 のスロットの数を足した。(i) の升目: 段 4 のホストは段 5 の写しの段が立つ間はモードなしで知らされ、束(段 4 の既定のパッケージ)の後は送らない。(iv) の升目: 段 2 と段 3 のホストは写しの既定の段の expo で送れ、モードなしで知らされる。段 2 のホストの間は UI の写しのスロットは使われない(kokeWM 自身の UI。m6-stage3-freeze 2)。緑の後、1 行の変異 4 つで名指した升目が赤になるのを見た(段 5 の写しの行、段 4 の列の知らせ、UI の写しの影、段 2 の列の UI。J-8869–J-8871)。

注(2026-12-05、段 5 の 4 度目の改め。judgment-log 147.4 の J-12238、147.5): L2 `app::policy::tests::tier5_hover`(FakePolicy のホスト)と `app::input::hover_tests`(Fixture の FloatingPolicy の道)を足した。`Hosted` の `connect` は、世界の後に来たものが段 5 より下では空、段 5 では PointerHover だけで最後(あれば)が SCENE であることを見る(`opened_told`、`connect_told` はそれを返す)。C# は `PointerHoverTests`(写し、`PointerOf`、`TierGate.Hears`、`FocusFollowsMouse`)と `UiWireTests.Enumerations` の `HoverCause` の行。e2e は足していない(2 つの STOP。確かめ直すふるまいは `target/m8/hover/gpu-pending.txt`)。(2026-12-05、直しの段。147.7 の J-12252)L2 に `a_reset_ends_the_hold_and_tells_the_window_there_as_scene`(机で押して窓まで引きずり、reset で SCENE(その窓))と `a_mode_that_takes_the_pointer_tells_no_window_and_its_end_the_window_there`(概観の開きで SCENE(なし)、終わりで SCENE(その窓))を足した。reset の `hover_settle` と `repoint` の `hover_looked` を消すとそれぞれが落ちる。

注(2026-12-06、段 5 の 5 度目の改め。judgment-log 148.4 の J-12311、J-12312、148.5): L2 `app::policy::tests::tier5_activation`(FakePolicy のホスト、mako の形の層の面)を足した: クリックの押しで作ったトークン、面を壊した後の通知のクリック、守り(アプリ自身のトークン、ほかのクライアントの押し、押しの寿命の後、キーのトークン、版 4)、最新の押しの決まり(後のクリック、打鍵、何もない所のクリック、kokeWM が取るキー。放しと動きは押しを終えない)。C# は `ActivationClickTests`(写し、規則、既定の断り、押しのないトークン)と `TaskbarRestoreTests`。e2e は足していない(2 つの STOP。変えた e2e と確かめ直すふるまいは `target/m8/focus/gpu-pending.txt`)。

## 7. 候補の前に決めること(開いた点)

1. 文字の影の半径の上限 32 か 64(P0-T。1.6)。注(2026-11-20、P0-T): 測って 64 を勧めた(J-8463)。W-T の T1 が定数と 1.2、1.6 の行を 64 にし、候補の前に閉じる(J-8522)。注(2026-11-20、W-T の T1): 64 にした(J-8528)。閉じた。
2. 計画 10 の Q2(アイコンにも影): (b) なら `text_shadows` の意味を「文字とアイコンの下」に広げ、1.2 の表を直す(番号は変わらない)。注(2026-11-20、ユーザーの答え): (a)(文字だけ)。1.2 は変えない。閉じた(judgment-log 126 章の J-8758)。
3. 計画 10 の Q5(波紋): (b) なら `CursorLive.mark = 2`(`UiNode`。16 ノード、1 辺 128 論理 px、APPEAR の track だけ、同時に 4 つ、寿命 2 秒)を足す。注(2026-11-20、ユーザーの答え): (a)(木の中の押しの動き)。`mark = 2` は足さず、2 は空けておくだけ。閉じた(J-8761)。
4. 計画 10 の Q7–Q9(送りの操作、送った後、置き場): 契約の面は変わらない(キーの形も `follow` も今の面にある。Q7 の (b)、(c) の `focused` だけは 10)。置き場は kokeWM の決まりで、Q9 の答えの 1 文を 1.2 の送りの当て方の注に書く(第 2 版で Q9 を窓のモードごとに書き直した。J-8440)。既定の expo の入力は答えで決まる。注(2026-11-20、ユーザーの答え): Q7–Q9 はどれも (a)。契約の面は変わらず、置き場の 1 文は 1.2 の送りの当て方の注に書いた。既定の expo の入力は `Drop(0) → SendDragged()`(`follow` は偽。124.3 の J-8675)。閉じた(J-8763–J-8765)。
5. ANGLE の不感帯と持ち上げの距離(S13 の手触りの後、R で凍らせる。J-8408)。 注(2026-11-21、凍結の候補。J-8866): 開いたまま。どちらも契約の固定の値(1.6)で記述子に入らないので、R で決めても `tier5.binpb` のバイトは変わらない。
6. m7 のマージの準備の直しが `policy.proto` の注を変えたら、取り込みの後に記述子を照らし直す。注(2026-11-20、CP-M8-1): 取り込み(8b31b67a)は `proto/` に触れず、取り込みの後の HEAD の記述子は `tier4.binpb` とバイトで同じだった(J-8510)。閉じた。m7 の後の取り込み(文書だけの見込み)が `proto/` に触れたら、もう一度照らす。
7. J-7932 の直しで段 1–4 の記録と今のスキーマの違いが出たら、その扱い(記録だけか、段 5 の凍結の前に直すか)。注(2026-11-20、K1): 出なかった(5 章の注)。閉じた。
8. 計画 10 の Q10(送った窓の焦点)と Q11(親とダイアログ): 契約の面は変わらない。答えで 1.2 の送りの当て方の注の文を替える。Q7 で (b) か (c) を選べば `OverviewSend.window.focused = 10` を足す(1.2)。注(2026-11-20、ユーザーの答え): Q10、Q11 は (a) で、1.2 の文は替えない。Q7 は (a) で、`focused` は足さない。閉じた(J-8763、J-8766、J-8767)。
9. live カーソルの木のノードの上限(2026-11-20、P0-C1 の案 256): 主のループに残る scene は、塗りと縁の 64 ノードで 19–24 µs、平らな 256 ノードで 33 µs(p99 59 µs)、koke-ui の上限の 4,096 ノードで 0.6–0.9 ms(推論)。W-C が製品の scene の数で値を決め、候補の前に 1.5 の断りと 1.6 の値に足す(J-8470、J-8523)。live は段 5 の新しい opt-in なので、断りを足せるのは凍結の前だけ。注(2026-11-20、W-C の C1。124.2 の J-8590): コードの真は、koke-policy の `ui::limits::MAX_CURSOR_NODES = 64` がどのカーソルの木にも(live にも)効く(`ui::check::cursor_tree`。段 3 で凍った値)。P0-C1 の「カーソルの木の上限は 4,096」は読み違いで、live の木の scene は 64 ノードまで(P0-C1 の測りで 19–24 µs、p99 ≤ 59 µs)。新しい断りも表の変更も要らない(1.4 の「上限は今のまま」のとおり)。閉じた。注(2026-11-20、W-C の C2。124.2 の J-8599): 製品の scene は koke-ui の `UiScene::new`(P0-C1 が release で測ったのと同じ道)で、64 ノードの上限の内の最悪は 19–24 µs(p99 ≤ 59 µs)。値は 64 のまま決め、1.6 の注に書いた。
10. live の ANGLE の binding の追い(回り方の補完)と、回りを持った戻り(回転の保存。2026-11-24、凍結の候補の後のユーザーの問い): 0 章のとおり、足す前にユーザーに聞いた。注(2026-11-24、ユーザーの答え): 「この2つは段5に足してよいです」(judgment-log 132.1 の J-9039)。C1 で契約(1.1、1.5、1.6)、C2 で振る舞い(1.4 の注、1.6)を入れた。閉じた。
11. ホバーの知らせ(2026-12-05、凍結の候補の後、M8 が `main` に入った後のユーザーの頼み): 0 章のとおり、足す前にユーザーに聞いた。注(2026-12-05、ユーザーの答え): 「段 5 に足す (Recommended)」(judgment-log 147.1 の J-12198)。`Event.pointer_hover = 16`、`PointerHover`、`HoverCause` を足し(1.1–1.3)、候補を作り直した(頭の状態の行)。閉じた。
12. mako の通知のクリックの押しの事実(2026-12-06、凍結の候補の後、M8 が `main` に入った後のユーザーの頼みの調べ): 0 章のとおり、足す前にユーザーに聞いた。注(2026-12-06、ユーザーの答え): 「KM1+KM2+KM5 (Recommended)」(judgment-log 148.1 の J-12268。その KM2)。`ActivationToken.from_press = 2` を足し(1.1)、候補を作り直した(頭の状態の行)。閉じた。

## 参照

- `docs/design/m8-plan.md`(計画)、`target/m8/m8-0/RT.md`、`RC.md`、`RO.md`、`RK.md`(読み手の注)。
- `docs/design/m7-stage4-freeze.md`(段 4。形の元)、`docs/design/m6-stage3-freeze.md`(段 3)。
- ADR-022(決定 1、4、5、15、16、T10)、ADR-031、ADR-032 決定 15、ADR-021。
- `docs/research/evidence/m8-p0/`(P0-T、P0-C1 の測り)。
- judgment-log 122 章(この案の判断)、123 章(段 K と P0 の判断)、J-3454、J-5392、J-5557、J-7416、J-7536、J-7932、J-7987、J-8096、J-8157–J-8159、147 章(段 5 の 4 度目の改め: ホバーの知らせ)、148 章(段 5 の 5 度目の改め: トークンの押し。段 3 の表の行 1、6、9 の意味の改め)。
