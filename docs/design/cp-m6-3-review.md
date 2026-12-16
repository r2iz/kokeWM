# CP-M6-3 の Codex の見直しと決め(記録)

- ステータス: 記録(2026-10-29、CP-M6-3 の統合の時点)。波 2b のプロトコル、CP-M6-3 の前の直しの束、波 3a、波 3b の見直し。ブランチ `m3` の 9a1913f の木。出どころは、仕分けと直しと統合の決めが A。ユーザーの決めに当たる指摘はない。
- 範囲: 827e0eb..9a1913f の差分(コミット「M6 wave 2b」の後から「M6 wave 3b」まで)。束 G1 は波 2b の 4 つのプロトコルと結線(wlr-output-management、wlr-foreign-toplevel-management、ext-workspace、wlr-output-power-management)と直しの束の Rust の芯(`KC/protocols`、`KC/app/shell*`、`KC/app/power*`、`KC/app/output_change*`、`KC/app/workspaces.rs`、`KC/app/tty`、`KC/app/profiles`)、束 G2 は UI の芯(`crates/koke-ui` の animate と layout と taffy の使い方の直し、`KC/app/ui*` の実体、revision、drive、layouts と安全網、convert、last_good、emergency、`KC/app/policy*` の UI の結線、`crates/koke-policy`、`proto`)、束 G3 は描く道(`KC/vk_smithay`、`KC/elements`、`KC/app/ui/text_cache*` と `paint*`、`crates/koke-text`、`KC/app/decoration.rs`、終わりの census)、束 G4 は Aero(`crates/koke-render` のぼかし、塗り、ブレンド、シェーダ、`crates/koke-gpu`、`KC/app/effects*` のぼかしの見張り、`KC/elements/ui/aero`、`KC/vk_smithay/frame*`)、束 G5 は IPC と kokectl(`crates/koke-ipc`、`KC/app/ipc*`、`crates/kokectl`、`data/man`、`data/completions`、門の script)、束 G6 は C#(`policy/`: SDK の K4 の残りと直しの束 FXE4、既定のパッケージ `Koke.Policy.Defaults`、見本と試験)。
- 同じ時に、波 3c の作業者 U8F、U9、U6 と、CP-M6-3 に持ち越した項目の作業者 CX(77.7 の J-4425、J-4426)を並べて回した。波 3c は 1 つ目のコミット(judgment-log 78 章)、直しと CX はこの CP のコミット(79 章)。直しの作業者の木は 9a1913f で、波 3c の物は見ていない(3c の物の見直しは CP-M6-4)。
- 元の記録(どれも git の外。ここには要点と ID だけを書き、Codex の答えそのものは写さない): Codex の答え `target/codex-review/cp-m6-3/{G1,…,G6}.md`(と `.err`、`.exit`、`.pid`)、直しの patch と報告と赤 `target/m6/cp3-fix/`(`G1.patch`–`G4.patch`、`red/G1/`–`red/G4/`、`G1-logs/`–`G4-logs/`)、CX の patch と赤 `target/m6/wave3c/`(`CX.patch`、`red/CX/`、`CX-logs/`)、統合の記録 `target/m6/integ-3c/`。
- 判断: `docs/design/judgment-log.md` の 79 章(J-4482–J-4535。作業者の仮の番号を統合で割り直した。この記録は「79 章の J-xxxx」と章を添えて引く)。
- 略: m6-plan の略(`KC/` = `crates/kokewm-core/src/`、`KR/` = `crates/koke-render/src/`、`CS/` = `policy/`、`PROTO`)。`G1-n` は束 G1 の n 番目の指摘(G2 は `G2-0n`)。判定と重さの言葉は M2 の記録(`docs/design/m2-codex-review.md` の 4 章)と同じ。

## 0. 要約

- **回した**: 6 つの束(gpt-6.1-sol、medium、read-only。G2、G4、G5 は fast)。6 つとも 1 回目で終了コード 0(やり直しはない)。stderr の誤りは起動の時の MCP の接続と config の注意の行だけで、見直しに関わらない。Codex は読むだけで、ビルド、試験、スクリプト、GPU、ほかのモデルは何も動かしていない。
- **指摘**: 28 件(Codex の重さ: critical 1、major 22、minor 5)。
- **仕分けの後**: 確か 25、重複 2(G1-2 は CP-M6-3 に持ち越した J-4409、G3-6 は J-4323 の試験の形と 4b に回した J-4429 の項)、取り下げ 1(G1-3。J-3931 (a) が決めて書いた振る舞い)。**critical 0**、**major 9**(G1-1、G1-2(重複)、G2-01、G3-1、G3-2、G3-3、G3-5、G4-1、G4-3)、**minor 19**。下げたのは G5-1(critical → minor)、G2-02–G2-09、G3-4、G3-6、G4-2、G4-4、G5-2(major → minor)。79 章の J-4528。
- **確かな major**: どれもこの CP の統合で閉じた(3 の 50)。直しの作業者 G1–G4 が試験が先で直し、見直し手が軽く見直した(G3 の見直し手は doc の表を 1 つ直した)。G1-2 は CX が J-4409 として kokeWM の側で直した(9 章、10 章。79 章の J-4529)。
- **持ち越し**(77.7 の J-4425、J-4426): CX が J-4409、J-4422、J-4089 (1)–(3)、J-4284 を試験が先で直した(10 章)。J-4089 (4) は K5。
- **minor**: 波 4a(直しの束 FX4 と、I4、K5、X5 の席)と 4b と S11 へ、試験が先で(11 章。79 章の J-4531)。
- **ユーザーの決め**: どの直しもユーザーの決めを変えない。ユーザーの決めに触れる指摘はない(12 章)。
- **おまけの判定**(12 の 21 (a)): **作る**(13 章。79 章の J-4532)。
- **暦**(14 章。79 章の J-4533): 今からの残りは S11 とユーザーの待ちを除いて約 1.4–2.9 日(おまけを入れて約 1.4–3.0 日)で、2.3 の次の知らせの線(4.5 日)は越えていない。

## 1. 束の記録

| 束 | 中身(範囲) | モデル | tokens | Codex の重さ(critical / major / minor) | 仕分けの後 | 判定(確か / 推測 / 取り下げ / 重複) |
|---|---|---|---|---|---|---|
| G1 | 波 2b の 4 つのプロトコルと結線、直しの束の Rust の芯 | gpt-6.1-sol、medium、read-only | 233,743 | 0 / 2 / 1 | 0 / 2 / 1 | 1 / 0 / 1 / 1 |
| G2 | UI の芯(koke-ui、`app::ui`、policy の UI の結線) | gpt-6.1-sol、medium、fast、read-only | 228,234 | 0 / 9 / 0 | 0 / 1 / 8 | 9 / 0 / 0 / 0 |
| G3 | 描く道(`ui_textures`、`elements::ui`、`text_cache`、`paint`、koke-text、終わりの census) | gpt-6.1-sol、medium、read-only | 224,697 | 0 / 6 / 0 | 0 / 4 / 2 | 5 / 0 / 0 / 1 |
| G4 | Aero(koke-render のぼかし、塗り、ブレンド、シェーダ、ぼかしの見張り、`elements::ui::aero`、`vk_smithay/frame`) | gpt-6.1-sol、medium、fast、read-only | 177,972 | 0 / 4 / 2 | 0 / 2 / 4 | 6 / 0 / 0 / 0 |
| G5 | IPC と kokectl | gpt-6.1-sol、medium、fast、read-only | 198,336 | 1 / 1 / 1 | 0 / 0 / 3 | 3 / 0 / 0 / 0 |
| G6 | C#(SDK、既定のパッケージ、見本と試験) | gpt-6.1-sol、medium、read-only | 174,606 | 0 / 0 / 1 | 0 / 0 / 1 | 1 / 0 / 0 / 0 |

- 仕分けは、束ごとの確かめ役が引かれた行を 9a1913f の木で読み直して確かめた(`git show` で読むだけ。ビルドと試験はしていない)。G1 は `app/power.rs`、`app/tty/changes.rs`、`app/profiles/wishes.rs`、J-3613、J-3931、J-3999、J-4017、J-4409、m6-output-change 2 章 6 の注 (iv)。G2 は `last_good.rs`、`set.rs`、`writer.rs`、`policy.rs`、`policy/declarations.rs`、`entity.rs`、`windows.rs`、`layouts.rs`、`budget.rs`、`drive.rs`、`playback.rs`、`playback/window.rs` と試験、e2e `nested_policy.rs`、ADR-031 決定 37 の注、m6-plan 4.3a の FLIP の行と C-50、J-4104、J-4284、J-4292、J-4297、J-4366。G3 は `paint.rs`、`text_cache.rs` と `worker.rs`、`paint/decorations.rs`、`runtime.rs`、`drive.rs`、`elements/ui.rs`、koke-text の `cache.rs`、ADR-031 決定 12、14、22、ADR-021 決定 11。G4 は KR の `backdrop.rs`、`backdrop/glasses.rs`、`frame.rs`、`plan/aero.rs`、`plan.rs`、`ops.rs`、`ops/blur.rs`、シェーダ `image_fill.frag`、`elements/ui/aero/{fill,glass}.rs`、`vk_smithay/frame.rs`、koke-geom の `scale.rs`、P2-12、J-3549、J-4341、J-4348、J-4390、J-4423。G5 は kokectl の `events.rs`、`completions.rs`、`table.rs`、koke-ipc の `event_stream.rs`、`app/ipc/{decorations,answer,connection}.rs`、koke-ui の `golden.rs`、3 の 43、49、J-3555、J-4422。G6 は SDK の `Precompute.cs`、`Resolver.cs`、`Decorations.cs`、FXE4 の記録。
- 下の 3–8 章の表は仕分けの表のまま(束ごとに列の形が少し違う)。

## 2. 仕分けの規則

- 重さは 65 章の J-3536 と同じ: **critical** は普通の入力で kokeWM が落ちうるもの、**major** は案のとおり作ると普通の使い方で間違うもの、資源が縛られないもの、凍結の前に決めないと意味が決まらないもの。**minor** は普通の構成で届かないもの、試験だけが足りないもの、ラベルと記録の問題。
- 普通の構成で届かない上限の近くの数え違いと、一時的な競りは minor に下げた(G2-02–G2-06)。相手が同じ uid の kokeWM の socket で、送り側が全体の予算で縛るものも minor(G5-1。落ちるのは kokectl だけ)。いまの製品の UI の道が使わない公開の API の欠けも minor(G4-4)。
- ユーザーの決めを変える決めはしない。
- 確かな critical と major が開いている間は、それに依る次の波を始めない(3 の 50)。この CP では直しの作業者を波 3c の作業者と並べ、直しを同じ統合の 2 つ目のコミットにした。

## 3. 束 G1(波 2b の 4 つのプロトコルと結線、直しの束の Rust の芯)

- Codex は major 2 件、minor 1 件(critical なし)。3 件とも 9a1913f のコードで照らした。G1-1 は確か(J-4017 の (a) が TTY の道で成り立っていない)。G1-2 はコードでは確かだが、CP-M6-3 に持ち越した J-4409 と重なるので重複とした(Codex の読みが J-4409 の (b) の答えになる)。G1-3 は取り下げ(J-3931 の (a) が決めて書いた振る舞いで、見直す時は S11 と決まっている)。重さは 3 件とも Codex のまま。
- 72.6 の J-4043 が CP-M6-3 で決めるとした W5P の見直し手の注(段 2 の群の切り替えと束の切り替えが同じ出力で互いを落とさず、最後に答えられたものが勝つ。J-3999)は、保つことに異論がない。足す試験(2 つの答えの順と片方の拒否の組み合わせ)は試験だけの穴なので表に入れず、4a の直しの束に置く(11 章)。

| id | Codex | 判定 | severity | 要点 | 直し |
|---|---|---|---|---|---|
| G1-1 | major | 確か | major(そのまま) | DPMS の Wake の点灯を KMS が断ると、`unwish_refused` の時点で理由が空になっている(Wake が idle をもう外した)。そのため `kept_power` が ExternalOff を作り、次の入力の Wake では点かない。J-4017 (a) が TTY の道で成り立たず、J-3613 (a) と食い違う | 試験が先。GPU L2: `fail_next_resume` で最初の入力が断られ、次の入力で head_on になる。外からの off は入力で点かない。L0: 断りの後の hold の全部の組の表。直し: `unwish_refused` に want の前の wishes と ask を渡し、`PowerHold::after_refused` で (Wake, Off) なら前の理由に戻す。明示の on の断りは ExternalOff のまま。J-4017 と J-3613 に注 |
| G1-2 | major | 重複(CP-M6-3 が持ち越した J-4409) | major(そのまま) | タスクバーの ActivateGroup を許す道は Follow だけで、フォーカスの先を選ばない。キー束縛の Switch は前の窓にフォーカスする。`settle_focus` は None のままにするので、戻った窓にキーボードの先がない。コードで確かめた | J-4409 の答えとして採る。試験が先: xunit で許しの along に Focus、拒否で Focus なし。e2e で `shell_shapes.rs:409` の `bound.activate()` を外し、1 出力と複数出力で activated とキーボードの先を見る。直し: `GroupWorkspaces.Activate` を足し、Switch と許しの callback の両方から呼ぶ(注: CX が kokeWM の側の形で直した。10 章、79 章の J-4529) |
| G1-3 | minor | 取り下げ | minor(そのまま) | 下位の RollbackFailed はすぐ返り、点け直された head の電源と色を照らさない。コードはそのとおりだが、J-3931 (a) が選んで書いた振る舞い(m6-output-change 2 章 6 の注 (iv))。Codex の直しは J-3931 が退けた (b) に当たる | 直さない。J-3931 の見直しの時(S11)の候補として注を残す。その時の狭い形: 点け直せた head の電源と色の段だけを照らす |

## 4. 束 G2(UI の芯)

- Codex は major 9 件(critical なし)。9 件とも 9a1913f を読んで確かめ、どれも確か。G2-08 は半分だけ当たっている(古い fade は残るが、目標の変わらない動く FLIP は正しい箱へ動き続けるだけ)。重複はない(3c の行の J-4423、J-4424、J-4417、CP-M6-3 への持ち越しの J-4409、J-4422、J-4089 (1)–(3)、J-4284、4b の e2e `nested_ui_last_good_restart` の J-4429 は試験の行で G2-01 は不具合なので別件、cp-m6-0/1/2 の指摘)。
- 重さ: G2-01 だけ major のまま。残り 8 件は minor に下げた: G2-02 は一時的な競り、G2-03–G2-06 は総予算(262,144 ノード、動きは 8,192)の近くか次の公開までの数え違いで普通の構成では届かない、G2-07–G2-09 は稀な再宣言の見た目と試験だけの穴。G2-04 と G2-05 は fade の予約の 1 か所で一緒に直せ、G2-06 と G2-07 は戻りばねの形(`Returning`)で一緒に直せる。

| ID | Codex の重さ | 重さ | 判定 | 指摘 | 場所 | 直し(試験が先) | ユーザーの決め |
|---|---|---|---|---|---|---|---|
| G2-01 | major | major | 確か | 写しの書きを予約した 1 秒以内に退避、GiveUp、段 1・段 2 の Welcome があると、期限の poll が空の ui から空の今の段を書き、最後の利用者の木を失う(J-4366、J-4421 に反する) | `last_good.rs:355-399`、`drive.rs` の `follow_last_good`、`policy.rs:639-713`、`declarations.rs:174-254` | L0: changed の後に source を空にして poll → Job.now が A。L2: 宣言 → 1 秒以内に退避 → 期限 → 開き直して空でない。直し: ui を空にする前に `LastGood::freeze` で待つ組を確定する | 触れない |
| G2-02 | major | minor(下げた) | 確か | open が awaited を残すので、古い configure の layout token が生きる。ループの予算が 2 回続けて尽きると、古い revision を新しい configure で公開しうる(一時的) | `entity.rs:282-299、392-449`、`windows.rs:573-616` | L0: 新しい configure の後に古い token の laid が false で、settle も false。直し: open で awaited = None | 触れない |
| G2-03 | major | minor(下げた) | 確か | 予算超過で非常の枠に替えても、configure は元の insets(40)のままで、公開は 28。断られた提案の seen を記録するので、予算が空いても選び直さない | `windows.rs:811-931、614-638`、`entity.rs:318-327` | L2: 小さい予算で、送る insets、sized、shown がどれも `EMERGENCY_INSETS`。予算を空けて touch すると選び直す。直し: Emergency に替えたら `ask_configure(EMERGENCY_INSETS)`、seen は替えた後のもの | 触れない |
| G2-04 | major | minor(下げた) | 確か | fade を作ってから予約し、断られても fade を描き続ける(台帳の外。P2-16 と J-4292 に反する。根は 8,192 で縛られ、残るのは fade の間だけ) | `drive.rs:769-787`、`windows.rs:690-706`、`playback/window.rs:234-266` | L0: 余地 0 の公開で fade なし。直し: 余地を `Playback::published` に渡し、入らない根はすぐ消す(G2-05 と一緒に) | 触れない |
| G2-05 | major | minor(下げた) | 確か | fade の終わりで `w.fading` と画像の pin を戻さない(次の公開か unmap まで) | `drive.rs:493-506、785-816`、`playback/window.rs:462-504`、`windows/tests.rs:1125` | L2: 時計を進めて run だけ回し、held と pin が戻る。直し: settle が変わった窓を返し、`set_fading` と pin を呼ぶ | 触れない |
| G2-06 | major | minor(下げた) | 確か | 結びの戻りばねが `take_motion` も moving の数え直しも通らない(J-4297 の 8,192 の外。働く結び 1,024 で縛られる) | `playback/window.rs:74-81、396-413、594-605` | L0: motions 0 で放すと宣言の値へすぐ戻り、jumped が 1 増える。直し: 戻りで `take_motion` し、moving に数える | 触れない |
| G2-07 | major | minor(下げた) | 確か | 再宣言で結びを外すと戻りを描かず跳ぶ。取り消しなのに release(速度つき)を使う(ADR-031 決定 37 の注) | `playback/window.rs:594-605、744-760` | L0: 途中で結びを外す公開の前後で値が連続し、初速 0。直し: `Returning { binding, transition }`、宣言から外れたら cancel | 触れない |
| G2-08 | major | minor(下げた) | 確か(半分) | 大きさの変わる公開で、前からの fade の組が古い箱のまま残る。目標の変わらない動く FLIP が続くのは害がない | `playback/window.rs:187-260` | L0: fade の途中でリサイズ → fading が空。直し: resized で `self.fading` を空にする | 触れない |
| G2-09 | major | minor(下げた) | 確か | 再宣言の e2e は `DECORATION_MOVES` の数だけを見て、値と速度の連続も、答えまでの前の実体も見ない(C-50)。L0 はあるが、`State` を通る L2 がない | e2e `nested_policy.rs:1118-1163`、`drive.rs:782` | L2: 答えを止める間は A の revision、答えの後に値が連続し、2 つの変異で赤。e2e の行に revision を載せる | 触れない |

## 5. 束 G3(描く道)

- Codex は major 6 件(critical なし)。確か 5(G3-1、2、3、5 は major のまま、G3-4 は major から minor)、重複 1(G3-6。J-4323 が置いた試験の形と、J-4429 が 4b に回した「FakeGpu の復旧の L2 に UI」に当たる。major から minor)。マージの前に直すのは確かな major の 4 件。G3-1 の直しでは、同じ `texture_tint` を使う G4 の Aero の `fill.rs`(J-4343 の止めの straight 戻し)と `glass.rs`(J-4342)も読み直す。

| ID | 要点 | 場所 | Codex の重さ | 判定 | 最終の重さ | 扱い |
|---|---|---|---|---|---|---|
| G3-1 | 色の掛け(tint)の α が RGB に掛からず、rgb > α の不正な premultiplied 値になる。半透明の tint で明るくなりすぎる | `app/ui/paint.rs:32-44`、`paint/tests.rs:56` | major | 確か | major | マージの前に直す。試験が先(手で計算した期待値の L0 と L3。rgb ≤ α の assert)。G4 の fill と glass も回して確かめる |
| G3-2 | 文字の worker の結果と、一部だけ済んだ upload の残りが、ループを起こさない(静かな画面で最長 1 秒、帯ごとに約 1 秒遅れる) | `text_cache/worker.rs:110-145`、`paint/decorations.rs:225-233`、`runtime.rs:877`、`drive.rs:442` | major | 確か | major | マージの前に直す。koke-text に知らせの callback を足し、app で calloop の Ping に結ぶ。upload の残りは BUSY_WAIT の busy にする |
| G3-3 | 箱が縮んでも前のラスタを全幅で描き、文字が箱からはみ出す(resize で縮める間ずっと) | `text_cache.rs:519-540`、`elements/ui.rs:505-545` | major | 確か | major | マージの前に直す。帯を frame の横の範囲で切り、src も同じだけ切る。worker を止めて箱だけを縮める L2 と L3 |
| G3-4 | フェードが終わったノードの `TextHolder` と要素の ID が、次の公開か unmap まで残る | `paint/decorations.rs:136-155`、`drive.rs:486-505`、`playback/window.rs:462` | major | 確か | minor(下げた。残るのは直前の公開の分だけで、次の公開か unmap で放される) | 直しの波で直す。settle の後に、フェードの終わった窓の `UiPaint` を retain する。時計だけを進める L2 |
| G3-5 | CPU のラスタの参照中の上限 64 MiB を確かめるのが求めのときだけで、まとめて出した求めの結果で越えられる | `text_cache.rs:349-395、552-570、316-321`、koke-text の `cache.rs:66-95` | major | 確か | major | マージの前に直す。`RasterCache` に `try_insert` と `try_acquire` を足し、入らない結果は空き待ちにする。結果を取り込む前に複数を求める L2 |
| G3-6 | `LostUnproven` の L2 が終わりの道を通らず、J-4430 との両立を見ていない | `paint/decorations/tests.rs:487`、`runtime.rs:1367` | major | 重複(J-4323 が決めた試験の形。4b に回した J-4429 の「FakeGpu の復旧の L2 に UI」) | minor(下げた。両立の心配は ADR-021 決定 11 がクライアントのバッファの規則なので、欠陥ではない) | 4b のとおり。今は試験の doc の言い過ぎを直すだけ(任意) |

## 6. 束 G4(Aero)

- Codex は major 4 件、minor 2 件(critical なし)。6 件とも 9a1913f のコードで確かめ、どれも確か。G4-2 は major から minor に下げた(J-4348 の (a) の判断で、OOM のときだけ起き、呼び手の結線は 3c)。G4-4 も下げた(製品の UI の道は `BLEND_SPACE` のテクスチャしか混ぜないので潜在の API の欠け)。重複はない。9a1913f では製品のガラスは tint だけを描く(J-4423)ので、G4-1、G4-2、G4-6 は 3c で `AeroFrame` を結ぶと表に出る(3c の結線と同じ統合で直した)。

| ID | Codex | 判定 | 重さ | 要点 | 場所 | 直し(試験が先) | ユーザーの決定 |
|---|---|---|---|---|---|---|---|
| G4-1 | major | 確か | major | 出力ごとのぼかしの中間の画像に 64 MiB の予算がない。鎖、捕まえの像、`GlassCache`(件数 64 だけ)をバイトで縛っていない。CP-M6-0 の P2-12 と J-3549 で決めた予算で、3c に回した記録もない。8K の FP16 では鎖の 2 段だけで約 83 MB。9a1913f ではガラスが tint だけなので潜在 | `KR/backdrop.rs:239-292`、`backdrop/glasses.rs:56` | L0: 8K の鎖と、大きなガラスの溜めで、持つバイトが予算内か。L2: 越えたガラスが tint に落ちるか。直し: `Backdrops` にバイトの勘定を持たせ、溜めの LRU を追い出してから予約し、足りなければ `BlurImages` を返して Fallback | いいえ |
| G4-3 | major | 確か | major | window と screen に留めた画像を `v_local`(ノードの変換の前の座標)で読むので、FLIP、ばね、transform のあいだ模様がノードと一緒に動く。ADR-031 決定 38 の「画面に対して止まる」に反する | `elements/ui/aero/fill.rs:225-243`、`shaders/image_fill.frag:37,55` | L3: 変換なしと、平行移動、拡大、回転をかけたもので、重なる画素が同じか(Node は動くことも見る)。直し: `PaintPush` の空いた語にノードの affine と留め方を入れ、window と screen では affine × `v_local` で読む。`gl_FragCoord` は出力の回転で単位が合わないので使わない | いいえ |
| G4-2 | major | 確か | minor(下げた) | `prepare_images` の確保の失敗が `RenderError::Gpu` のままで、`BlurImages` にならない。半径 1 のガラスは Fallback に届かない。J-4348 (a) が分けないと決め、OOM のときだけ起き、呼び手の結線も 3c(J-4423)なので下げた | `KR/frame.rs:560-575` | L0: ガラスの像の最初、途中、鎖の段に OOM を注入し、どれも `BlurImages` になるか。DeviceLost、Copy、Invert は `Gpu` のままか。直し: `entry.blur` が Some なら `BlurImages` を返す。3c の結線と一緒にし、J-4348 を改める | いいえ |
| G4-4 | major | 確か | minor(下げた) | decode か adapt の要る Texture と Plane は、`Blended` で非 normal にすると `BlendBase::of` が None を返して消える。製品の UI は `BLEND_SPACE` で描くので、公開の契約の潜在の欠け | `KR/plan/aero.rs:379-391,445`、`plan.rs:1621-1629`、`ops.rs:647` | L0: 色の変換のある Plane と Texture を `Blended(Add)` にして、draw が 0 件にならないか。直し: (a) `TextureColor` と `PlaneColor` の基を足し、L3 で CPU の参照と比べる。(b) 契約を blend-space に狭め、vk_smithay の mixes で `is_blend_space` を見て normal で描く | いいえ |
| G4-5 | minor | 確か | minor | スケールが 4 を越えると、64 論理 px を `BlurFilter::MAX_RADIUS`(256 物理 px)がまた縛る。スケール 8 では 32 論理 px になる。J-4341 はスケール 4 までしか考えていない | `aero/glass.rs:205`、`ops/blur.rs:41,67`、koke-geom の `scale.rs:35` | L2: スケール 1、4、8、16 で radius/scale == 64 か。直し: `MAX_RADIUS` を 1024 にし `MAX_LEVEL` を上げる(予算で縛る)。または、限りとして J-4341 に記録する | いいえ |
| G4-6 | minor | 確か | minor | 捕まえのないフレームの `draw_glass` は `recorder.glass` を通らず、reuses と LRU の used が増えない。J-4390 の reuses が少なく出る。像は slot が持つので見た目への害はない | `aero/glass.rs:126-145`、`vk_smithay/frame.rs:476`、`backdrop/glasses.rs:86` | L2: ガラスの外だけを damage にしたとき、runs が変わらず reuses が増えるか。直し: 描いた key を `GlassCache` に知らせ、1 フレーム 1 回だけ数える(二重に数えない) | いいえ |

## 7. 束 G5(IPC と kokectl)

- Codex は critical 1、major 1、minor 1。3 件とも 9a1913f のコードで仕組みを確かめ、どれも確か。重く付けすぎていたので 2 件を下げた(G5-1 は critical から minor、G5-2 は major から minor)。cp-m6-0/1/2 の見直し、3c の持ち場、CP-M6-3 に回した J-4409、J-4422、J-4089、J-4284、J-4429 の波 4 と S11 のどれとも重ならない。G5-2 は J-4422(debug ui の返事の形)と同じ返事に触るので、そこで一緒に扱うのがよい。G5-2 の直しで「4096 ノード」と 3 の 49 の「ゴールデンと同じ形」は変えず、切り詰めは採らない。

| id | Codex の重さ | 仕分けの重さ | 判定 | 主張 | 場所 | 直し(試験が先) | ユーザーの決め |
|---|---|---|---|---|---|---|---|
| G5-1 | critical | minor(下げた) | 確か | kokectl events の受け手が、組み立て中の `sync_chunk` の総量を縛らず、joined と `Partial::data` の 2 か所で同じデータが増え続ける。相手は同じ uid の kokeWM の socket で、送り側は一式を全体の予算 8 MiB(3 の 43、J-3555)で縛るので、手を加えた相手か壊れた送り側のときだけ起きる。落ちるのは kokectl だけ | `kokectl/src/events.rs:88-96`、`koke-ipc/src/event_stream.rs:167-194` | 小さな受けの予算を注入し、行の上限以下の chunk で予算を越えた push が Malformed(kokectl は exit 3)になる L0。受けの予算(案 64 MiB、送り側の 8 MiB とは別の定数)を `checked_add` と `try_reserve` で検べ、2 重持ちをなくす | なし |
| G5-2 | major | minor(下げた) | 確か | debug ui WINDOW の文字の形が 1 MiB を越えると、受け入れた木でも返事が failed になる(exit 1)。`WindowAppId` の app_id を切り詰めず、文字の上限にも数えないので、上限の内の木で起きる。診断の命令 1 つだけで、出力の誤りも kokeWM への影響もない | `app/ipc/decorations.rs:87`、`answer.rs:411-415`、`connection.rs:264-273`、`koke-ui/src/golden.rs:52-58、94` | 上限の内の木を本物の `Connection` と kokectl に通し、組んだ文字が `describe()` と同じで exit 0 になる L1(今は赤)。同じ revision に留めたページ取り(UTF-8 の境で 128 KiB)を足し、kokectl が繋いで全文を出す。切り詰めは 3 の 49 を壊すので採らない | なし |
| G5-3 | minor | minor | 確か | help の topic の補完が、どの位置でも先頭の語を返す。`help debug u` で ui が出ず、`help debug` の後に output などが出て、選ぶと使い方の誤り(exit 2)。bash、zsh、fish の 3 つとも | `kokectl/src/completions.rs:150`、`table.rs:328-329、530-538` | `help debug u` から ui、`help debug` から debug の下だけ、`help debug ui` から候補なし、を確かめる L0。`Value::Topic` では help の後の語を `table::topic` にかけ、次の語だけを返す | なし |

- 注(2026-10-29、波 4a の作業者 I4。judgment-log 81.5 の J-4638–J-4640): 3 件とも試験が先で直した。G5-1 は koke-ipc の `EventStream` の受けの予算(`SNAPSHOT_RECEIVE_MAX` 64 MiB、`with_snapshot_limit`、`checked_add` と `try_reserve`)と、組んだ文字を 1 回渡す `take_joined`(kokectl は写しを持たない)。G5-2 は `debug ui WINDOW` の文字の形を 128 KiB のページにし(`text_page`、`text_next`。違う revision のページは `refused`)、kokectl の `ui_pages` が 1 つの接続で組んで全文を出す(本物の `Connection` を通る L1 と、偽の kokeWM の kokectl の試験)。G5-3 は help の後の語を `table::topic` にかけ、次の命令の語だけを返す。

## 8. 束 G6(C#)

- Codex は minor 1 件(critical と major なし)。Codex は J-4080、J-4081、J-4085 を記録済みとして数えていない。覆いの注(e2e の再宣言の試験が、保存の直前の速度から spring と FLIP が続くことを見ていない)は数えない(値は別の試験が見ている。G2-09 と同じ穴)。

| ID | Codex の重さ | 判定の重さ | 判定 | 内容 | 場所 | 直し |
|---|---|---|---|---|---|---|
| G6-1 | minor | minor(変えず) | 確か | Key に改行があると、兄弟の順の違う 2 つの状態が `string.Join("\n", …)` で同じ鍵になる。`Order` が null を返して変種に分けるはずが 1 つの組に戻り、`Children` で `InvalidOperationException` を投げる。`Decorations.cs` の呼び手は `DecorationException` しか捕らないので、前の宣言を保つ道を通らずに呼びが失敗する。型名の segment には改行が入らないので、起きるのは Key に改行があるときだけ。FXE4 のエスケープ(`%`、`/`、`~`)の外で、open items にも記録にもない | `Precompute.cs:487-488`(`Merger.Group`)、`:463-464`、`Resolver.cs:78-79` | 試験が先: Row の中で Key が "a" と "a\nk:a" の Box の順を `s.Focused` で入れ替え、ClientArea は Row の外に置く。投げないこと、Row が 2 つの変種になり Present が補い合うことを L0 で確かめ、直す前に赤を見る。直し: 変種の分けを `(UiList<string>)[.. Children.Select(c => c.Segment)]` で GroupBy する(`UiList` は並びで等価と hash を持つ) |

## 9. 直しと試験(確かな major)

どれも試験が先で、赤を見てから直した(赤は git の外の `target/m6/cp3-fix/red/` と `target/m6/wave3c/red/CX/`)。直しの作業者の木は 9a1913f で、統合が波 3c の上に当てた(79 章の J-4526)。

| 指摘 | 作業者 | 直し | 試験(赤を見たもの) | 判断 |
|---|---|---|---|---|
| G1-1 | G1 | `PowerHold::after_refused(asked, shown)` の 4 つの規則(見せるのが on なら理由なし。(Wake, off) は頼みの前の hold がモニタを off にしていたときだけその hold に戻す。off で理由が残ればそのまま。ほかは外の off)。`OutputWishes::kept_power(identity, shown, asked)`。TTY の `power_monitors` だけが `want_asked(wishes, asks)` で頼みと前の望みを渡し、ほかの呼び手は今までどおり | GPU L2 `app::tty::gpu_tests::power::a_wake_kms_refused_is_asked_again_by_the_next_input`(断られた wake は次の入力が頼み直す、外の off は入力で点かない、断られた明示の on は次の明示の on だけが点ける)。L0 `app::power::hold::tests::hold_after_each_refused_step`、`hold_after_refused_every_hold_ask_and_shown_power`(断りの後の hold はいつも見せるものと合う)、`a_refused_wake_is_the_timeouts_again` | 79 章の J-4482–J-4486。J-3613 と J-4017 に注 |
| G1-2(J-4409) | CX | 10 章 | 10 章 | 79 章の J-4514–J-4517、J-4529 |
| G2-01 | G2 | `LastGood::freeze(source)`: 書きが待っていればその時の方針の組を確定し、期限の poll はそれを書く。2 つ目の freeze は 1 つ目を保ち、ホストの束(`changed`)と `disable` が外す。`State::freeze_last_good` を退避の前、GiveUp の前、段 1 と段 2 の Welcome に | L0 `app::ui::last_good::tests::a_due_write_keeps_the_host_s_sets_from_before_kokewm_s_own_ui`、L2 `app::ui::drive::tests` の退避、GiveUp、段 2 のホストの 3 本(写しを開き直して今の段が最後の宣言) | 79 章の J-4487、J-4488 |
| G3-1 | G3 | `texture_tint(opacity, tint)` を掛けの premultiply × 不透明度に、`premultiplied` は色の premultiply に `texture_tint(1, tint)` を掛ける。Aero の塗りとガラスは変えずに試験で確かめた(塗りの straight は declared × tint になった) | L0 の手の値の行(tint の α 0、128、255、どの行も rgb ≤ α)、L3 `vk_smithay::gpu_tests::ui::ui_translucent_tints_match_hand_values`(赤で 85 画素) | 79 章の J-4489–J-4491。J-4132 を訂正 |
| G3-2 | G3 | koke-text の汎用の知らせ `TextWorker::spawn_waking(library, limits, wake)`(lock の外、フォントを置いた時と今の結果を列に置いた時)、app の calloop の ping `text_cache::worker::loop_wake`(`Runtime::insert_text_wake`、3 つの backend に 1 行ずつ)、帯と画像の upload の残り(予算で止まったときだけ)を `UiPaintRan::uploads_left` にして `decorations_deadline` の BUSY_WAIT に | L0 `the_wake_is_called_when_fonts_or_a_result_wait_for_a_poll`、L2 `a_loop_says_when_bands_are_left_to_go_up`、`the_worker_wakes_a_quiet_loop_until_every_band_is_up`(素の calloop のループ)、GPU L3 `bands_left_to_go_up_keep_a_decorations_deadline`(守りの `a_raster_held_back_by_the_gpu_bound_leaves_no_loop_due` は赤なし) | 79 章の J-4492–J-4495。J-4288 の前半を果たした |
| G3-3 | G3 | `elements/ui.rs` の `text_pieces` が帯を箱の左右(物理 px の境で外へ丸める)で切り、`src` も同じだけ切る。縦は帯のまま、押し込まない | L2 `a_shrunk_title_box_cuts_the_previous_raster_at_its_edges`、L3 `ui_a_shrunk_title_box_draws_nothing_past_its_edge`(赤で 259 画素) | 79 章の J-4496 |
| G3-5 | G3 | koke-text の `RasterCache::try_insert` と `try_acquire`(`NoRoom`。ほかに参照中がなければ 1 つは入れる)。入らない結果は持たず、持ち手は空き待ち、参照中が減ったら 1 回ずつ求め直す | koke-text L0 `the_raster_cache_takes_references_within_its_bound`、L2 `results_asked_at_once_keep_the_referenced_cpu_bound` | 79 章の J-4497、J-4498 |
| G4-1(と G4-2) | G4 | 出力ごとの `Backdrops` が鎖のレベルとぼかしの捕まえの像(溜めの分を含む)を 1 つの勘定 `koke_render::BLUR_BYTES`(64 MiB、FP16 の 8 バイト)で数え、確保の前に `make_room`(溜めだけが鍵を持つガラスを古い方から忘れる)、入らなければ `RenderError::BlurImages(OutOfMemory { EffectCache })` で Fallback。鎖の足りないレベルは全部入るときだけ作る。ぼかしの捕まえの像の本当のメモリ不足も `BlurImages`(G4-2)。`Backdrops<I = Image>` を外に出さない `BackdropImage` で generic に | L0 `backdrop::tests`(8K の鎖を作らずに断る、溜めが予算の内で古いものから退く、持たれたぼかしは退かない、下げた予算)、GPU L3 `aero_a_glass_past_the_blur_budget_falls_back_to_its_tint` | 79 章の J-4499–J-4505、J-4512、J-4513 |
| G4-3 | G4 | koke-render の `ImageAnchor { Shape, Target }`(`ImagePaint::anchor`)。`Target` は push の空いた 3 語に形の写像の 3×3 を入れ、`image_fill.frag` が写した点で読む(被覆は `v_local` のまま)。CPU の参照は画素の点で読む。app は node を `Shape`、window と screen を `Target` に | L0 `an_image_fixed_to_the_target_pushes_the_shapes_map`、参照の試験、kokewm-core `images_fixed_to_the_window_or_the_screen_stay_under_the_nodes_transform`、GPU L3 koke-render `an_image_fixed_to_the_target_stays_under_its_shapes_map`、kokewm-core `aero_images_fixed_to_the_window_or_the_screen_stay_under_the_nodes_transform` | 79 章の J-4506–J-4511 |

- **統合の継ぎ目**(79 章の J-4527): G4 の `Target` の画像を U9 の曲げの層に動かすと、写しの矩形が出力の所に残っていた(U9 の `FillElement::moved` は画像の留め方を知らなかった)。試験が先で、`Target` の写しも層の整数 px だけ動かした。G4 の予算の断り(`BlurImages`)は U8F の `State::aero_frame_done` の `blur_allocation_failed`(78.1 の J-4441)にそのまま届き、出力のぼかしは tint に落ちる(G4 の残りの「製品の結線は 3c」は 3c で果たされた)。

## 10. 持ち越し(作業者 CX が決めたもの)

| 項目 | 直し | 試験(赤を見たもの) | 判断 |
|---|---|---|---|
| J-4409(G1-2) | ext-workspace の束の切り替えを当てた後にフォーカスのある窓がなければ、切り替えた出力が見せる窓のうち最後にフォーカスした窓へフォーカスを戻し、ポリシー(FocusChanged)とキーボードに知らせる(`State::focus_back_on`、`wm::Windows::recent_focus_on`、`wm::focus::Focus::recent`)。along の命令がフォーカスした窓はそのまま、断られた束は何も戻さない。F1F の e2e の回り道(`ShellBound::activate`)を外した | L2 `app::policy::tests::workspace::a_commit_back_gives_the_focus_back_to_the_window_that_had_it`、L0 `wm::focus` の `the_most_recent_window_that_can_have_the_focus_is_found_without_taking_it`、e2e `headless_shell_edges_frame` が回り道なしで通る、`nested_workspace_multi_output_commit` | 79 章の J-4514–J-4517、J-4529 |
| J-4050 / J-4089 (1) | kokectl の `want` と `test_outputs` が候補の VRR(`vrr_asks_of`)を TEST と最初の modeset に渡す | GPU L2 `app::tty::gpu_tests::vrr::kokectls_vrr_and_mode_change_carries_the_vrr_it_asks_into_its_test_and_first_modeset` | 79 章の J-4518 |
| J-4053 / J-4089 (2) | 断られても head が求めたものを見せる段は断りにしない(DEBUG、`refused` に入れない)。当たるのは同じ構成で建て直して消した head の SDR の色の段だけ。HDR の段の断りは今までどおり WARN | L0 `app::output_config` の `the_sdr_of_a_head_made_anew_and_off_is_no_refusal`(log を捕まえて) | 79 章の J-4519 |
| J-4085 / J-4089 (3) | C# の `DecorationSet.Hold` が、送りの中の `WindowUnmapped` で忘れた窓を場所を戻した後にもう一度忘れる戻しを置く | xunit `DecorationEmissionTests.AWindowUnmappedInAnEmissionThatWasNotSentStaysForgotten` | 79 章の J-4520 |
| J-4422 | `State` が `ShowsDecorations` を実装し、`named_counts` が全部の数に名を付ける(窓、動き、`ops_cut`、写しの `copy_*`。写しのない会は出さない)。返事の形は同じ | L2 `app::ipc::decorations::tests::every_count_of_the_decorations_is_named` | 79 章の J-4521 |
| J-4284 / J-4426 | `send_decoration_configure` が送った configure を `Told` にし、窓の状態か mode が前に伝えたものと違えば `configure`(insets を計り直す)にする | L2 `app::ui::drive::tests::an_insets_configure_that_carries_new_states_is_told_with_them` | 79 章の J-4522 |

- J-4089 (4) は K5(凍結の候補)に残した。CX の見直し手は直しなしで受けた(79 章の J-4525)。注(2026-10-29、K5): J-4089 (4) を直した(ホストが UI を運んだ答えを seq で覚え、その `AnswerDropped` で場所を宣言し直す。J-4615)。

## 11. 後に回すもの(minor と見直し手の注)

79 章の J-4531。どれも試験が先で。波 4a の席は 14 章。

| 項目 | 行き先 | 注 |
|---|---|---|
| G2-02–G2-09(UI の芯の 8 件) | 4a の直しの束 FX4(`app/ui` の entity、windows、playback、drive。U5 の後の持ち主のない所) | G2-04 と G2-05、G2-06 と G2-07 は一緒に直す。**済んだ**(80.1 の J-4536–J-4542。G2-07 の描く順は J-4553。G2-09 の e2e の行は 4b) |
| G3-4(フェードの終わりの持ち手) | 4a の FX4 | settle の後に retain。**済んだ**(80.1 の J-4539。公開と同じ `follow_decoration_fades`) |
| G4-2 の注入の表(OOM の位置ごとの L0) | 4a の FX4(試験だけ) | 直しは G4-1 と一緒に入った。**済んだ**(80.1 の J-4546) |
| G4-4(色の変換のある Plane と Texture のブレンド) | 4a の X5 の席(`KR/plan.rs` の持ち主) | (a) か (b) は X5 が決める。注(2026-10-29、波 4a の X5): (a) を採った(ブレンドの基 `TextureColor` と `PlaneColor`。judgment-log 81.1 の J-4557) |
| G4-5(スケール 4 を越える半径)、G4-6(捕まえのないフレームの reuses) | 4a の FX4 | G4-5 は直すか J-4341 に限りとして書く。**済んだ**(G4-5 は限りとして J-4341 に記録。80.1 の J-4547。G4-6 は J-4548) |
| G5-1、G5-2、G5-3(kokectl と IPC) | 4a の I4 の席 | G5-2 のページ取りは J-4422 の返事と同じ所。**済んだ**(81.5 の J-4638–J-4640。7 章の注) |
| G6-1(Key の改行) | 4a の K5 の席(C# の SDK) | 注(2026-10-29、K5): 直した(試験が先。変種の分けの鍵を `UiList<string>`。xunit `ChildrenWhoseKeysHoldANewlineInAnotherOrderAreAVariantOfTheirOwn`。judgment-log の J-4616) |
| G3-6(試験の doc の言い過ぎ) | 4b(J-4429 の FakeGpu の復旧の L2 と一緒) | 任意 |
| G1-3(下位の RollbackFailed) | S11(J-3931 の見直しの候補) | 狭い形の注を残した |
| J-3999 の試験(2 つの答えの順と片方の拒否) | 4a の FX4 | J-3999 は保つ(72.6 の J-4043 の決め)。**済んだ**(80.1 の J-4549) |
| 3c の残り(78.4 の J-4480) | 4a の FX4 と I4、4b、S11 | `under_client` を根のほかで落とす、曲げの層の塗りの commit、描く前の組み直しの当たり直し、ぼかしの効果の購読の事象。FX4 の 3 つは**済んだ**(80.1 の J-4543、J-4551、J-4544、J-4545、J-4552)。ぼかしの事象も**済んだ**(I4。81.5 の J-4637)。4b の項は 81.6 の J-4655 |
| G1 の J-4484(断られた logind の Resume は外の off のまま) | 変えない(前の振る舞い。S11 で見る) | 変えるなら J-3613 (a) と ADR-030 決定 24 を改める |
| G2 の J-4488(退避の間の束は手渡しの後の次の束まで写しに書かれない) | 変えない(J-4366 の「書きを始めるのは束だけ」) | 写しは次の束で追いつく |
| G3 の J-4288 の後半(帯の残りの 4 ms の BUSY_WAIT) | そのまま(S11 で費用を見る) | worker の結果の半分は果たした |
| G4 の J-4502(8K の FP16 では鎖のレベル 2 つ以上のガラスが tint だけ) | ユーザーへの知らせ(待たない。handoff.md) | 予算は推論の 64 MiB のまま |

- 注(2026-10-29、波 4a の直しの束 FX4。judgment-log 80.1 の J-4536–J-4550。試験が先、赤は `target/m6/wave4a/red/FX4/`): FX4 の項はどれも閉じた。G2-02(J-4536)、G2-03(J-4537)、G2-04(J-4538)、G2-05 と G3-4(J-4539)、G2-06 と G2-07(J-4540)、G2-08(J-4541)、G2-09(J-4542。`State` を通る L2。e2e の行は持ち主の K5 の席なので 4b)、G4-2 の注入の表(J-4546)、G4-5(J-4547。限りとして J-4341 に記録)、G4-6(J-4548)、J-3999 の試験(J-4549)、J-4480 の 4a の項: 根のほかの `under_client`(J-4543。WARN の所は見直しの J-4551)、曲げの層の塗りの commit(J-4544。直した)、描く前の組み直しの当て直し(J-4545。hover の窓だけは検証の J-4552)。G2-07 の描く順は検証の J-4553(宣言の順)。

## 12. ユーザーの決めに触れるもの

- ない。どの指摘の直しも、ユーザーの決め(デコレーションだけ、`Build(WindowState)` と先の評価か組み直し、ばねと速さを保つ行き先の変えと対話の放しの速さ、FLIP、窓の状態だけの insets、ClientArea の下の既定のガラスと opaque の下の飛ばし、作ったままのぼかし(J-4252)、4096 ノードと 256 を越える木の worker、深い木の直しと安全網(J-4253)、M6 の UI の木の曲げ、C# の組み込みと既定のデコレーション、最後に良かった宣言の写しと写しのないときだけの非常の枠、非常の枠を強いる kokectl の命令なし(12 の 30)、出力の管理の J-3814 (a) と J-3815 (b))を変えない。G5-2 は「4096 ノード」と 3 の 49 を変えない形にした。

## 13. おまけの判定(12 の 21 (a))

79 章の J-4532。

- **条件 1(確かな critical と major)**: この CP の確かな major 9 件(重複の G1-2 を含む)はどれもこのコミットで閉じ、critical はない。開いているものはない。
- **条件 2(計の残りの見積りが 9 章の上の端の内)**: 工数の計は 40.85–59.1 週 + 予備 2–3 週のまま(この CP の直しは波 3c と並べた作業者の内で、見積りを足さない)。最長の道の残りは X1 → X3 → K5 → F1 → F2 → S → R の約 6.0–9.25 週で、計の上の端の内。暦は 14 章: 今からの残りは S11 とユーザーの待ちを除いて約 1.4–2.9 日、おまけ(C2–C5、計の外の 2–2.75 週。4a と 4b の作業者 3 と 5 の席に並べ、副段は増やさない)を入れて約 1.4–3.0 日(推論。副段ごとに lock の待ちと統合で +0.5–2 時間)で、2.3 の知らせの線(今からの残り 4.5 日)の内。CP-M6-1 で確定した暦の上の端(CP-M6-1 の後の残りで S11 とユーザーの待ちを除いて 3.1 日)は波 2a で越えてユーザーに知らせ(70.6 の J-3923)、その後の上の端はこの 4.5 日の線。
- **判定**: どちらも満たすので **おまけを作る**(波 4 の C2 → C3 → C4、C5)。`DeclareCursor`(番号 19)は段 3 に入れて作る(凍結は M6 のマージ。K5 の凍結の候補に入る)。削る順の先頭であることは変えない: 4a か 4b の統合で暦が 4.5 日の線を越える見込みになったら、そこで削り(付録 A、`DeclareCursor` を入れず番号 19 を `reserved` にして段 4 へ。K5 の範囲)、ユーザーに知らせる。
- 読みの違い: 確定した暦の上の端(3.1 日)を条件 2 の「上の端」と読めば満たさず削ることになる。この CP は、波 2a からの知らせの線(4.5 日)を今の上の端と読んだ(推論)。ユーザーが削るほうを選べば、K5 で番号 19 を `reserved` にし、4a と 4b の作業者 3 を F と付録 C の異常系へ回す(5 章の波の表の注)。

## 14. 暦と波 4a の置き場

79 章の J-4533、J-4534。

- **実測**(推論を含む): 波 3c の作業者(U8F、U9、U6、CX)と CP-M6-3 の Codex の見直し(07:22–07:31)と仕分けと直しの作業者(G1–G4)と見直し手が 2026-10-29 07:22–11:27(約 4.1 時間。lock の待ちを含む。U6 と U8F が最も遅い)、統合と 2 つのコミットの全部の門が 11:28 から 13:50 まで(約 2.4 時間。合わせた木の写しの作業木での build と `check.sh`、試験が先の 2 つの継ぎ目の直し、2 つのコミットの全部の門を含む)。合わせて 約 6.5 時間。3c は最長の道の外(U6、U9、U8 の残り)で、最長の道は進んでいない。CP-M6-1 の後の通しは約 44 時間 で約 7.25–10.25 週、**最長の道の 1 週に約 4.3–6.1 時間**(3b の後の 3.7–5.2 時間より遅い。最長の道の外の副段と CP が続いたため)。
- **副段で数え直した暦**(74.8 の J-4250 の形): 残りの副段 2 つ(4a、4b)を実測の 1 つ 5.2–9.0 時間(1b、2a、2b、3a、3b、3c と CP-M6-3)で 10.4–18 時間、R と最後で 2–6 時間、CP の見直しと直し 2 回(4、R)で 0.09–0.37 日、soak 0.25–0.5 日、予備 0.5–1 日。**今からの残りは S11 とユーザーの待ちを除いて約 1.4–2.9 日**(S11 と回し直しの 1.5–3 日を入れて約 2.9–5.9 日。おまけを入れて約 1.4–3.0 日、S11 を入れて約 2.9–6.0 日)で、**2.3 の次の知らせの線(4.5 日)は越えていない**。最長の道の残り(約 6.0–9.25 週)を通しの率で数えると約 26–56 時間 で、副段の数えの中に入る。工数の見積り(40.85–59.1 週 + 予備 2–3 週)は変えない。次の知らせの線は 4.5 日のまま。
- **波 4a の置き場**(5 章の波の表の 4a の行のまま。おまけを作るので作業者 3 は C2): 作業者 1 は X1(`app/screenshot`、koke-dbus の Shell.Screenshot)、作業者 2 は X5(`app/capture`、`KR/plan.rs` の持ち主、encode の覆い。G4-4 も)、作業者 3 は C2(おまけ。`app/cursor`、`output::planes` の行。`KR/plan.rs` は作業者 2 に頼む)、作業者 4 は K5(凍結の候補。J-4089 (4)、G6-1、`DeclareCursor` を段 3 に)、作業者 5 は I4 と文書(G5-1–G5-3、ぼかしの効果の購読の事象)。並べて直しの束 FX4(11 章の minor と 3c の残り)。**4b**: X3 → X2、X4、C3 → C4、F1 と F2、C5 と e2e の全部。77.7 の J-4429 の項(e2e `nested_ui_last_good_restart`、F1 の TTY の行と glass と曲げの `EdgeScene`、`nested_shell_edges`、`nested_shell_device_lost`、`LOSS_SPACING`、C-41 の L2 と回したスケールの L3、xwayland-satellite の見分け、e2e のフォントの隔離と `[ui] font_*`、FakeGpu の復旧の L2 に UI、app を通る HDR の L3、`poll` の組の費用、S11 の s11-glass の費用、`Places::sync` の費用)と 78.4 の J-4480 の 4b の項。

## 15. 門

79 章の J-4535。主の作業木の stage した木(1 つ目のコミットの上)で、包み(`flock build.lock`、`capped.sh --mem 16G`、`env --default-signal=INT,QUIT,HUP`、sccache と表示とバスを外す)の下(`target/m6/integ-3c/c2/`): `scripts/check.sh` rc 0(workspace の試験 5987 通り、0 落ち、19 無視。fmt、clippy 2 回、check-deps、check-forbidden、check-spdx、Smithay の patch の検べ)、`scripts/check-cs.sh` rc 0(xunit 561)、指紋、`check-gpu.sh --tier full -p koke-gpu -p koke-render -p kokewm-core` rc 0(GPU の試験 5074 と重い `headless_color_budget`)、`check-gpu.sh --tier full -p kokewm` rc 0(e2e 636 と重い 14)、指紋。どの GPU の回も前後の指紋は同じ(`*.fp-rc` が 0)、`target/locks/no-gpu` はなく、ユーザーの kokewm の会はなかった。落ちた試験も回し直しもない。門の前に写しの作業木で同じ patch の木(統合の 2 つの直しの前)の `check.sh` も rc 0。門の後に変えたのは文書だけ(`check-forbidden.sh` と `check-spdx.sh` を回し直した)
