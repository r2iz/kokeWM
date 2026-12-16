# 契約 v2 の段 2: 凍結の表、状態の表、遷移の規則の表、wire の見本(案)

- ステータス: 指し示し(2026-10-14、M4 の波 4 の V8)。1–7 章と 10 章は `docs/adr/0022-policy-contract-v2.md` の「追記: M4 の段 2(凍結の候補)」の S1–S7、S10 に移した(同じ番号。見出しは指し示しとしてここに残る)。8 章(wire の見本)と 9 章(凍結と互換の試験)はここに残る。それより前の履歴: 案(2026-10-10。M4 の波 0 に git の外で書き、M4 の始めのコミットでここに入れた)。凍結の候補は波 4 の V8、最後の凍結は再関門 R の後(m4-plan 7.4)。
- 置き場: 4 章の `.proto` は V1 で `proto/kokewm/policy/v1/policy.proto` に足し(スケッチ `docs/design/policy-v2-proto-sketch.md` の 4 章と一緒に)、8 章の見本は V1 で `proto/kokewm/policy/v1/testdata/tier2/` に作る。
- 根拠: `docs/design/m4-plan.md`(第 1 版)の 3 の 24–30、4.6、4.8、5 章の V1–V8、12 の 6 と 9–13、`docs/design/judgment-log.md` の J-152–J-159、スケッチの 4 章、6 章、7 章、ADR-022 の決定 5–11、15、17、20。
- **番号の確かめ**(2026-10-10、M4 の波 1 の V): 2 章の表の番号、型、oneof の所属と 3 章の列挙の値を、`.proto` に足した後の `protoc` 36.1 の記述子で 1 つずつ確かめた。全部が表のとおりで、直したところはない。
- **番号**: スケッチの番号はそのまま使う。計画が足したのにスケッチに番号のないもの(効果のパラメータ、きっかけの MINIMIZE と STATE、`SnapZone.transition`、内側の縁の旗、`Request::ActivateGroup` とその答え、`Activate.source`)は、この案で次の空きから振った(2 章の表で「新」と書いた行。judgment-log J-656)。V1 の最初に、実装の前の 1 回の表で `protoc` に通して確かめ、変えたらここを直す。
- 効果の ADR は ADR-027(m4-plan の第 1 版は「ADR-026」と書いたが、0026 は M3 の H4 が使った。J-642)。この文書が「ADR-022 の追記」と書く所は、移した後の追記を指す。
- 注(2026-10-11、M4 の波 2 の VW。実装で決めた細部。ADR-022 の追記「M4 の波 2」): 段 1 の World は群の隠す窓を `hidden_by_policy` で見せる(5 章の表の段 1 の群の行。`tier::hidden_by_group`)。段 2 のホストは Welcome の後の丸ごとの World を待って世代を始める。7.1 の「ManageReply に群がない」は map したときの出力の今の群、kokeWM の側の例外として、許した activation が群に隠れた窓に当たれば、その窓の出力を窓の群にする(J-798)。7.4 の区域は角が縁より先(J-803)、最大化の区域も `snap_zone` を付ける(組み込みは 0。J-805)。7.7 の待つ activation の置き換えも `AnswerDropped`(J-818)、断った activation の `along` は当てる(J-819)。8 章の適合のベクトル(`conformance/`)は段 1 の見本のままで、そのハーネスはホストを段 1 で迎える(段 2 の適合は V8。J-814)。

## 0. 概要

段 2(決定 5–11、15、17、20)を M4 で実装し、M4 のマージで凍結する。その後の足し算は段 4(M7+)まで待つ(厳しい変換は、知らない oneof の枝と列挙の値で FromPolicy を丸ごと捨てるため)。凍結の候補の後に段 2 の面に足すものが見つかったら、足す前にユーザーに聞く(m4-plan 2.3)。この案は、決定 8 と 9 の「なければ動かさない」を改め(10 章の 1。J-152)、決定 9 のきっかけを広げ(J-156)、決定 10 に kokeWM から始める群の切り替えの要求を足し(J-157)、決定 7 に `Activate` の出どころを足し、決定 20 の開いた問いを閉じる(J-158)。

## 1. 版

ADR-022 の追記「M4 の段 2(凍結の候補)」の S1 に移した(2026-10-14、V8)。

## 2. 凍結の表(段 2 で足すもの)

ADR-022 の追記「M4 の段 2(凍結の候補)」の S2 に移した(2026-10-14、V8)。

## 3. 列挙の値(凍結)

ADR-022 の追記「M4 の段 2(凍結の候補)」の S3 に移した(2026-10-14、V8)。

## 4. `.proto` の足し(スケッチの 4 章にないもの)

ADR-022 の追記「M4 の段 2(凍結の候補)」の S4 に移した(2026-10-14、V8)。足したものの正は `proto/kokewm/policy/v1/policy.proto`、凍結の候補の形は `proto/kokewm/policy/v1/frozen/tier2.binpb`。

## 5. 段ごとの送り分け(スケッチの 6 章に足す)

ADR-022 の追記「M4 の段 2(凍結の候補)」の S5 に移した(2026-10-14、V8)。

## 6. 上限(決定 17。スケッチの 7 章を改める)

ADR-022 の追記「M4 の段 2(凍結の候補)」の S6 に移した(2026-10-14、V8)。

## 7. 状態の表と規則の表

ADR-022 の追記「M4 の段 2(凍結の候補)」の S7 に移した(2026-10-14、V8)。小見出しの番号はそのまま。

### 7.1 群の見え方と例外の表(m4-plan 3 の 27、4.6。L0 の表の試験にする)

ADR-022 の追記の S7.1。

### 7.2 `Request::ActivateGroup` の状態の表(12 の 11。J-157。PR-17)

ADR-022 の追記の S7.2。

### 7.3 遷移の規則の表(12 の 6、12 の 10。J-152、J-156。PR-17)

ADR-022 の追記の S7.3。

### 7.4 効果とパラメータの照合

ADR-022 の追記の S7.4。

### 7.5 束の当て(m4-plan 3 の 26。決定 15、17。PR-15)

ADR-022 の追記の S7.5。

### 7.6 宣言の組の寿命(決定 15 の M4 の実装)

ADR-022 の追記の S7.6。

### 7.7 答えと一緒の命令(決定 20。J-158)

ADR-022 の追記の S7.7。

## 8. wire の見本(Rust と C# が同じに読む。m4-plan 4.6。PR-16)

- 追記(2026-10-10、M4 の波 1 の V): `.frames` は JSON から C# の試験が作る(`Tier2FixtureTests`、`KOKE_REGEN=1`)と決めた。手で作った枠の `"handmade"` は使わず、流れの途中で終わる見本は `"cut"`(末尾から落とすバイト数)で JSON から作る。4 と 5 は向きごとに 2 つのファイル(`unknown-enum-to-policy`、`unknown-enum-from-policy`、`resync-twice-to-policy`、`resync-twice-from-policy`)。期待の形は `crates/koke-policy/tests/tier2_fixtures.rs` の頭。ADR-022 の追記 M4 の波 1 の 6。
- 置き場: `proto/kokewm/policy/v1/testdata/tier2/`。見本ごとに 2 つのファイル:
  - `<名前>.frames`: wire のとおりのバイト(varint の長さ + 本体の枠が 1 つ以上)。これが正。
  - `<名前>.json`: `{"about", "direction": "to_policy" | "from_policy", "frames": [各枠の protobuf の JSON(知らない列挙の値は数)], "expect": [各枠の後の解釈]}`。読みやすい形と期待で、`.frames` を JSON から作るか(V1 で決める)、手で作った枠は `"handmade": true`。
  - 1 MiB の見本は大きいので、バイトでなく作り方(`"recipe"`。元の World と、詰める題と、本体の大きさ)と、作ったバイトの sha256 を持つ。どちらの試験も作り方から同じバイトを作り、sha256 を照らしてから読む。
- 読み手: Rust は koke-policy の試験(`crates/koke-policy/tests/tier2_fixtures.rs`。wire の `Decoder`、両向きの変換、`delta::apply`)、C# は xunit(`Tier2FixtureTests`。`Frames` の読み、ホストの `WireMapping` と差分の当て)。期待は契約の DTO と SDK の型の段で書き、両側が同じ期待に照らす。
- 既存の適合の見本(`proto/kokewm/policy/v1/conformance/*.json`。段 1 の筋書き)は変えない。

| 名前 | 向き | 中身 | 期待(Rust と C#) |
|---|---|---|---|
| 1. `focus-cleared` | to_policy | 丸ごとの World(serial 1、窓 1 にフォーカス)→ `WorldDelta { serial 2, base 1, window_focus: FocusUpdate {} }`(中の `window_focus` なし)→ `WorldDelta { serial 3, base 2 }`(包みなし、窓 1 の題だけ変わる) | 2 の後はフォーカスなし。3 の後もフォーカスなし(包みがなければ変わらない)、題は新しい値 |
| 2. `empty-parts` | to_policy | 丸ごとの World(出力 2、stack [2, 1]、群 2)→ `WorldDelta { outputs: OutputsUpdate {}, stack: StackUpdate {}, groups: GroupsUpdate {} }` → 包みのない差分 | 2 の後は出力、stack、群がどれも空。3 の後も空のまま(空と「変わらない」を分ける) |
| 3. `remove-and-update` | to_policy | (a) 窓 3 が `windows` と `removed` の両方にある差分。(b) 世界にない窓を `removed` に名指す差分 | どちらも形の誤り: 当てない(世界は前のまま)、ホストは `Resync` を送る。Rust の `apply` は型つきの誤り。kokeWM の `delta` はこの形を作らない(往復の proptest) |
| 4. `unknown-enum` | to_policy と from_policy | (a) to_policy: `WindowInfo.state = 9` の差分。(b) from_policy: `SetAnimationRules` の規則の `effect = 8` の `Commands` | (a) その差分を当てず、ホストは `Resync`(C#)。Rust の試験の読み手も同じ誤り。(b) kokeWM は `BadEnum` でその FromPolicy を丸ごと捨て、WARN、接続は保つ(厳しい変換。決定 2)。C# の SDK はこの値を作れない(列挙の型) |
| 5. `resync-twice` | to_policy と from_policy | (a) to_policy: 丸ごとの World(serial 4)→ base 3 の差分(合わない)→ base 5 の差分 → 丸ごとの World(serial 6)→ `WorldDelta { serial 7, base 6 }`。(b) from_policy: `resync` が 2 つ続く | (a) ホストは最初の合わない差分で `Resync` を 1 回だけ送り、丸ごとの World が来るまで差分を捨てて 2 回目を送らない。serial 6 を採り、7 を当てる。(b) kokeWM は `Resync` ごとに丸ごとの World を 1 つ返し、serial は増える(L2 の `Remote` の試験) |
| 6. `reconnect-serial` | to_policy | 接続 A(`Welcome`、丸ごとの World serial 1、差分 serial 2)→ 接続 B(`Welcome`、丸ごとの World serial 5、差分 serial 6 base 5) | ホストは `Welcome` で前の世界を捨て、B の世界を当てる。kokeWM の serial はプロセスの中で増え続け、接続をまたいで戻らない(`KC/app/policy.rs` の `serial`)。接続の最初の世界はいつも丸ごと(前の接続の世界に対する差分を送らない) |
| 7. `frame-1mib` | to_policy | 作り方: 題を詰めた丸ごとの World で、本体がちょうど 1,048,576 バイトと 1,048,577 バイト | ちょうど 1 MiB は両側が受ける。1 バイト越えは `TooLarge` で断り、その接続は切る(Rust の `Decoder` の `MAX_FRAME`、C# の `Frames.DefaultMaxFrame`) |
| 8. `stalled-reader` | to_policy | 完全な枠 2 つの後に、3 つ目の枠の途中で終わるバイト | ホストは 2 つを当て、途中の枠は当てずに、流れの終わりでセッションを終える。Rust の `Decoder` は 2 つを返して残りを持ち、誤りにしない。kokeWM の側(L2): ホストが読まない間も合成器は止まらず、読まれないバイトが `RemoteLimits::unread`(4 MiB)を越えたら切って(`ChannelError::Unread`)FloatingPolicy に落ち、次の接続は `Welcome` と丸ごとの World から |
| 9. `unspecified-effect`(案。計画の 8 つに足す) | from_policy | `SetMinimized.transition { effect 0, duration 300 }`、`Place.transition { effect NONE }`、`ManageReply.open { effect ZOOM, params slide }` | 1 つ目は指定なし(config の既定)、2 つ目は即時、3 つ目は合わないパラメータでその項目を断り指定なし。C# の読みは SDK の `Transition.Unspecified`、`Transition.None`、断る対象(SDK は合わないパラメータを作れない) |

## 9. 凍結と互換の試験(V8)

- `proto/kokewm/policy/v1/frozen/tier2.binpb`(`protoc --include_imports --descriptor_set_out`)をコミットし、凍結の試験(Z7b の段 1 の形に足す)が、段 1 と段 2 の凍った記録の全部のメッセージ、フィールド(番号、名前、型、ラベル、oneof の所属)、列挙の値が今のスキーマにあって同じであることを見る。足したものは通り、消した、名前や番号や型を変えたものは落ちる。見本の壊す変更(写しのスキーマでフィールドを消す、番号を付け替える)で落ちることを確かめる。
- `World.pointer` の `[deprecated = true]` が prost の `#[deprecated]` と C# の `Obsolete` に出ることと、`-D warnings` と `TreatWarningsAsErrors` の下で生成のコードが通ること(段 1 を話す変換と SDK の写しの所だけで許す。prost-derive 0.14.4 が deprecated のフィールドの `Message` の実装で警告を出さないかも、ここで確かめる)。`Activate.token` は deprecated にしない(段 1 で使う)。
- 互換の行列(e2e。PR-16): (i) 古いホスト(K2 の雛形を段 1 の SDK で)× M4 の合成器 `nested_stage1_host`、(ii) M4 のホスト(段 2 の SDK)× 段 1 の合成器(M3 の `main` のビルドを作業者の target に固定)`nested_tier2_host_on_tier1_compositor`、(iii) 段 2 → 段 1 → 段 2 の同じセッションでのホストの差し替え(群で隠れた窓がどの段でも失われない)`nested_tier_switch_keeps_hidden_windows`。ホットリロードで Reset と宣言の束 `nested_policy_reset_bundle`。
- 凍結の候補は V8、最後の凍結は再関門 R の後。凍結の後の段 2 の面の足し算は段 4 まで待つ。
- **状態(2026-10-14、V8)**: 凍った記述子(`frozen/tier1.binpb` と `tier2.binpb`)と互換の試験(`crates/koke-policy/tests/compatibility.rs`)、`World.pointer` の deprecated の確かめ(Rust と C#)、互換の行列の (i) と (iii) の e2e(`nested_stage1_host`、`nested_tier_switch_keeps_hidden_windows`)と L2、(ii) は適合の試験。(ii) の e2e、`nested_policy_reset_bundle`、段 2 の適合のベクトルは開いたまま。ADR-022 の追記の S11–S13。

## 10. ADR-022 の決定の確定と改め(M4 の完了で)

ADR-022 の追記「M4 の段 2(凍結の候補)」の S10 に移した(2026-10-14、V8)。

## 参照

- m4-plan 3 の 24–30、4.6、4.8、5 章の V1–V8、6.1、12 の 6 と 9–13、付録 A
- judgment-log J-152–J-159、J-273
- スケッチ `docs/design/policy-v2-proto-sketch.md`(1 章、2 章、4 章、6 章、7 章、9 章)
- ADR-018(決定 8、11)、ADR-027(効果の描画と fx。決定 9、10)
- コード: `proto/kokewm/policy/v1/policy.proto`、`crates/koke-policy/src/`(`check.rs`、`floating.rs`、`session.rs`、`wire/convert.rs`、`wire/frame.rs`)、`crates/kokewm-core/src/app/policy.rs`、`app/policy/`(`remote.rs`、`remote/channel.rs`、`failover.rs`、`bridge.rs`)、`app/activation.rs`、`policy/Koke.Policy.Host/`(`GenerationalPolicy.cs`、`PolicySession.cs`)、`policy/Koke.Policy.Sdk/Workspaces.cs`
