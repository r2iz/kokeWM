# CP-M5a-1 の Codex の見直し(記録)

- ステータス: 記録(2026-10-15、直しの波と統合の時点)。束 C1–C4 の見直し、仕分け、直しの波(束 C2 の作業者と、git の外の K0 の minor の直し)、統合(1 つ目のコミット「CP-M5a-1 fixes」。1bfaa85 の上)と門まで。
- 範囲: ブランチ `m3` の 99ef3bd..1bfaa85(CP-M5a-P の直しと試験の仕組みの直しのコミット 75e4b2e と、M5a の波 1 のコミット 1bfaa85)。
- 元の記録(どれも git の外。ここには要点と ID だけを書き、Codex の答えそのものは写さない): Codex の答え `target/codex-review/cp-m5a-1/<束>.md`(と `.err`、`.exit`)、その仕分け(統合の指示に写したもの)、直しの作業者と見直しの報告(統合の指示)、赤の記録(`target/m5a/cp1-fix/red/C2-1/`、`target/m5a/k0fix/red/K0-minors/`)、patch(`target/m5a/cp1-fix/C2.patch`。K0 は `target/m5a/k0fix/k0-minors.diff`)、門のログ(`target/m5a/cp1-fix/C2-logs/`、`target/m5a/k0fix/minors/`、統合は `target/m5a/wave2/integ1/`)。
- 判断: `docs/design/judgment-log.md` の 31 章(K0 の minor は 31.1 の J-1680–J-1697、束 C2 の直しは 31.2 の J-1698–J-1714、統合は 31.3 の J-1715 から)。
- 略: `core/` = `crates/kokewm-core/src/`、`SU/` = `third_party/smithay/src/`、`KT/` = `crates/koke-timing/`。判定と重さの言葉は M2 の記録(`docs/design/m2-codex-review.md` の 4 章)と同じ。束の名は Codex に渡した束の名で、波 1 の作業者の名とは別(束 C1 は 75e4b2e、束 C2 は H1、D1、D2、束 C3 は T1 と T3、束 C4 は V1 と X0 を見た)。

## 0. 要約

- **回した**: C1、C2、C3、C4 の 4 つの束。4 つとも終了コード 0 で、1 回で完了した(再試行なし)。Codex は読むだけで、ビルド、試験、GPU と KMS の操作は何もしていない。
- **指摘**: Codex は 13 件(critical 0、major 9、minor 4)。仕分けの後は critical 0、major 1、minor 12。判定は確か 12、重複 1(C4-1 は波 3 の X1 の L2 と重なる)。C3-2 は一部を取り下げた(Codex の主な例は誤り)。束をまたぐ重複はない。cp-m5a-p-review の 6 章の開いた項(`SKIP_CURSOR_ONLY_UPDATES` の写し、P1-2、P3-1、P3-4)を Codex が「閉じていない」としたものは、新しい指摘として数えない。
- **確かな major**(1 件。**閉じた**): C2-1(Smithay の `try_assign_primary_plane` は `Kind` を見ないのに、D2 の `decide` は primary の候補がないフレームでも primary の旗を立てる。D3 が結ぶと、方針が外した要素や断った候補が `Unspecified` のまま primary に載りうる。FakeScanout の primary の規則が `Kind` を見ていたので L2 で見えなかった)。
- **minor**(12 件): どれもこの直しの波では直していない(6 章)。C3 の 3 件(再生の忠実さ)は、実機の stats で余裕を較正し直す前(S9a の後)に直す。C1-1、C1-2、C2-2、C2-3、C4-2、C4-3、C4-4 は小さく、次の直しの波で直すことを勧める。C1-3 は後に回す。C4-1 は X1(波 3)が持つ。
- **今の製品で表に出るもの**: ない。C2-1 は `decide` が製品からまだ呼ばれない(D3 が波 2 で結ぶ)うちに閉じた。ほかは試験の仕組み、偽物、再生、まだ呼ばれない口の話。
- **ユーザーに聞くこと**: ない。C2-1 の Codex の案(Smithay の patch で `RenderElement` に primary を問う口を足す。ADR-002 でユーザーの承認が要る)は採らず、kokeWM の中だけで閉じた。
- **K0 の minor**(CP-M5a-P の 6 章の K0 の残り。git の外): K0-12、K0-3、K0-1、K0-7 と、手軽な K0-2、K0-9、K0-11 を同じ直しの波で試験を先に直した(4 章)。S9a の探りの sha256 は `682efc52b7558e412bac06f586378fa5fc16ae276aefb68559275d9af473af3c`。

## 1. 束の記録

| 束 | 中身 | モデル | tokens | Codex の重さ(critical / major / minor) | 仕分けの後 | 判定(確か / 推測 / 取り下げ / 重複) |
|---|---|---|---|---|---|---|
| C1 | CP-M5a-P の直しと試験の仕組みの直し(75e4b2e: patch 13 の VRR、ネストの presentation、P3-2、PipeWire の fixture、短い runtime の道、effects-run の記録) | gpt-6.1-sol、medium | 187,808 | 0 / 2 / 1 | 0 / 0 / 3 | 3 / 0 / 0 / 0 |
| C2 | 保持と退役(H1)、`ScanoutChain` の旗と結果(D1)、面の方針(D2) | gpt-6.1-sol、medium、fast | 165,764 | 0 / 3 / 0 | 0 / 1 / 2 | 3 / 0 / 0 / 0 |
| C3 | 予測のスケジューラの土台(T1)と取りこぼしの分け方(T3) | gpt-6.1-sol、medium | 128,683 | 0 / 3 / 0 | 0 / 0 / 3 | 3 / 0 / 0 / 0(C3-2 は一部取り下げ) |
| C4 | EDID の VRR の範囲(V1)と KMS の操作の順と原子の計画(X0) | gpt-6.1-sol、medium、fast | 141,725 | 0 / 1 / 3 | 0 / 0 / 4 | 3 / 0 / 0 / 1 |
| 計 | — | — | 623,980 | 0 / 9 / 4 | 0 / 1 / 12 | 12 / 0 / 0 / 1 |

## 2. 仕分けの規則

CP-M4-4 の記録(`docs/design/cp-m4-4-review.md`)の 2 章と同じ。どの指摘も 1bfaa85 のコード(`git show 1bfaa85:<path>`)と vendored の Smithay(`SU/backend/drm/compositor/mod.rs`)で機構を確かめた。重さは今の製品で届くか、起きる時間の窓と見え方で決めた。偽物や再生の中だけの差で製品に届かないもの、今の結線が正しく回帰の試験だけが足りないもの、ユーザーの許しの要る回の同時の 2 回でしか起きないものは minor に下げた。まだ呼ばれない口(`decide`)の穴は、呼ばれた時に方針の意味(理由と取れた面)を壊すなら major のままにした(C2-1)。C3 は再生(`KT/tests/replay.rs`、`start.rs`、`estimate.rs`)を Python に写して見本の数を出し直し、指摘の条件が見本で何件起きるかを数えた(ビルドも cargo も回していない)。Codex のコードの案はそのまま使わなかった。

## 3. 各束の仕分けの表

### 3.1 C1(CP-M5a-P の直しと試験の仕組みの直し)

Codex は exit 0 で終わった(187,808 トークン。コードを読んだだけで、ビルド、試験、スクリプトは回していない)。指摘は 3 件(Codex の重さで major 2、minor 1)。3 件とも `git show 1bfaa85:<path>` で確かめた。見たのは `scripts/effects-run.sh`、`scripts/check-gpu.sh`、e2e の `artifacts.rs`、`headless_effects.rs`、`headless.rs`(e2e のロックは `HeadlessSession::start` の中で取る)、`core/app/nested.rs` の 770–800 行、`nested/host_commits.rs`、`presentation.rs` と `tests.rs`、`testkit/fake_wl_host.rs`、`testkit/sandbox.rs`、各試験での `Sandbox::for_test` の呼び出しの数、cp-m4-r1-review の 3.4 章と 7 章(S4-5)、cp-m5a-p-review の P2-1 と P2-2 の行と 4 章。3 件とも確かで、重さは 3 件とも minor にした。どれも既存の記録とは重ならない: C1-1 は S4-5 の直し(`mktemp`)では塞がらない別の穴、C1-2 は P2-2 で「先に書く」と決めた試験の書き漏れ(L0 しか書かれていない)。どれも波 2 の予定には入っていない。

| ID | Codex の重さ | 判定 | 重さ(変えた理由) | 中身 | 直し(試験を先に) | ユーザーの判断 |
|---|---|---|---|---|---|---|
| C1-1 | major | 確か | minor(下げた。同じ checkout で同じ種類の load か soak を同時に 2 回動かしたときだけ起きる。どちらの回もユーザーの許可が要る。S4-5 と同じ理由) | effects-run の記録は `mktemp` で回ごとに分かれた。しかし成果物は共有の `target/e2e-artifacts/<test>/` に書かれ、finish でそこから `cp -r` される。B の `Artifacts::new` は e2e のロックを取る前に共有のディレクトリを消すので、A の stats が消えた inode に書かれ、A の記録に B の verdict が入りうる。S8 はその `verdict.txt` を読む。S4-5 の直し(J-1554)が残した別の穴 | 赤: `effects_run_script` で、印を書く stand-in の 2 回を同時に始め、各記録の印が自分のものだけであること。直し: `effects-run.sh` が `KOKEWM_E2E_ARTIFACTS_ROOT=$record/artifacts` を `env_set` に足し、`named_after` で GPU の命令を作り直す。`cp -r` はやめる。`artifacts.rs` の `base_dir` はその変数を優先する | 不要 |
| C1-2 | major | 確か | minor(下げた。今の結線は正しく、足りないのは回帰の試験だけ。もとの P2-2 も minor) | 上限(64)で押し出したフレームを `frame_discarded_one` に渡す `nested.rs:795` を、どの試験も守っていない(上限の試験は `HostCommitFrames` の L0 だけで、ネストの GPU の試験は 2 件の commit だけ)。P2-2 で「先に書く」とした 65 件の試験が書かれていない | 赤(写しの作業木で 795 行を消す変異): ネストの `Session` と偽のホストで、presentation の通知を送らせずに feedback と commit を 65 回。最古の feedback が Discarded を 1 度だけ受け、遅れた presented が他を変えず、最新は正しい時刻で presented、残りは通知なし。製品のコードは変えない | 不要 |
| C1-3 | minor | 確か | minor(変えず。今の lib の試験は `for_test` を合わせて約 25 回しか呼ばず、64 に届かないので今は落ちえない) | sandbox の残骸の試験は、probe から 2 度目の `for_test("stale")` までの間に、並ぶ試験がプロセス共有の `ROOTS` を 64 個以上使わないことを前提にしている | 後に回す。案: 残骸を消して作り直す部分を private な `replace_test_root(root)` に分け、自分の sandbox の中の固定の道で確かめる(または範囲を広げて前提を注に書く) | 不要 |

### 3.2 C2(保持と退役 H1、`ScanoutChain` の旗と結果 D1、面の方針 D2)

Codex は exit 0 で、C2.md(113 行)を残して 1 回で終わった(165,764 トークン。stderr には binary_ninja_mcp の MCP の接続の誤りと設定の警告しかなく、どちらも無害)。指摘は major 3 件で、critical はない。3 件とも 1bfaa85 のコードと vendored の Smithay で筋道を確かめ、判定は 3 件とも確か。仕分けの後は major 1 件、minor 2 件(C2-2 と C2-3 は偽物の試験の仕組みの中だけの話で製品に届かず、ADR-028 決定 7 は偽物を Smithay の写しにしないと定めている)。重複はない: cp-m5a-p-review にも、波 1 から波 2 への渡し(J-1525 の `SKIP_CURSOR_ONLY_UPDATES`、偽物の面に shm を載せない D1 の見直し)にもない。D3 の予定は `Kind` の付け方を絞るだけで、Smithay の primary が `Kind` を見ない穴は閉じない。H1、GBM のカーソルの BO、色の 2 つの性質で Codex が新しい問題を見つけなかったことは、そのまま受ける。FB とカーソルの BO の census は文書のとおり後の作業(D3、C1)に残す。

| ID | Codex | 判定 | 重さ | 要点 | 直し(試験を先に) | ユーザーの判断 |
|---|---|---|---|---|---|---|
| C2-1 | major | 確か | major(変えず) | Smithay の `try_assign_primary_plane`(`SU/backend/drm/compositor/mod.rs:2950`)は `Kind` を見ない。`Kind` で絞るのは cursor(`:3076`)と overlay(`:3761`)だけ。primary を試すのは最後の可視要素で、kokeWM のクリア色は不透明の黒(`kms.rs:92`)なので、出力を覆わない最背面の dmabuf の窓や層の壁紙でも試す。それなのに D2 は NoCandidate でも primary の旗を立てる(`planes.rs:407`、表 1.2 の行 8)。D3 が結ぶと、方針が外した要素や拒否した候補が primary に載り、理由と取れた面が食い違う。偽物の "kind" の場合(`plane_tests.rs:273`)はこの誤りを固定していて、D3 の L2 では見えない | L0: `Try` の primary の候補がない(候補なし、拒否、overlay だけ)⇒ primary の旗なし。偽物の primary から `Kind` の検査を外し、Smithay と同じ規則にする。"kind" の場合を改め、`decide` の旗で 3 つの場合とも primary が取れない L2 を足す。実装: D2 は `Try` の候補があるときだけ primary の旗を立てる(行 8、I8、ゴールデン)。D3 には「primary の候補は不透明な領域が出力を覆う surface だけ」を渡す。m5a-tables 1.2 と 1.3、ADR-028 決定 4 の注、judgment-log に「`Kind` は overlay と cursor を、旗は primary を絞る」を書く。Codex の Smithay の patch の案は採らない。**閉じた**(4 章) | 不要 |
| C2-2 | major | 確か | minor(下げた) | 偽物は primary の拒否の後、`else if`(`fake_scanout.rs:744`)で overlay を試さず合成に落とす。Smithay は primary の後に cursor と overlay へ進み(`:2879-2937`)、overlay が取れれば ZeroCopy になる。拡大する全画面のゲームのように、primary に断られて overlay に載る道は実際にある。ただし差は試験の仕組みの中だけで製品には届かず、ADR-028 決定 7 も偽物を写しにしないと定めている | 試験: primary が拒否され overlay が通る ⇒ primary は Composited、overlays はそのバッファ、ZeroCopy、rendered は偽。両方拒否 ⇒ `Rendering(Some(primary の理由))`。既存の試験(`:303`)は overlays を 0 にして残す。実装: primary が取れたときだけ break し、overlay を独立した `if` にして、理由は最初のものを残す。J-1595 と ADR-028 の追記に書く。直しの波で直す(この波では直していない。6 章) | 不要 |
| C2-3 | major | 確か | minor(下げた) | 偽物は、出力を覆うだけで不透明かを見ずに primary に載せ、背後を一括で Skipped にする(`:724-742`)。半透明の全画面の候補では背景が消え、GPU の仕事なしになる。Smithay は不透明な領域で遮りを決め(`:1873-1960`)、primary は最後の可視要素にだけ試す(`:1990-2010`)。今の試験の要素は不透明な単色なのでどの試験もこの道を通らず、製品にも届かない。C2-1 の直しで方針もこの形の候補を出さなくなる | 試験: 色付きの背景の上に、出力を覆う半透明の候補を置く。overlay なし ⇒ 両方が描かれ、背景は Skipped でない。overlay あり ⇒ 手前は overlay で、背景は合成。実装: 偽物を 2 段にする(opaque_regions で可視と Skipped を決めてから面を割り当て、primary は最後の可視要素だけ)。覆わない primary を断る規則は FakePlanes の力として明示する。直しの波で直す(C2-1 の直しで偽物の primary の選びは「残る見える要素の最後」になった。半透明の扱いと複数の前の要素で隠れる場合は残る。6 章) | 不要 |
| (問題なし) | — | — | — | Codex が問題なしとしたもの: H1(表 3.2 の追記と照らした早期の release、`Buffer` の写しだけの保持、退役の証拠と未送信の破棄を分けること、`app.scanout_holds` の census と出力の終わりの検査)、GBM のカーソルの BO と GPU の作り直しの関係、色の 2 つの性質(SDR と PQ)。FB とカーソルの BO の census と、偽物への `SKIP_CURSOR_ONLY_UPDATES` の写しは、文書のとおり後の作業(D3、C1)に残す | なし | — |

### 3.3 C3(予測のスケジューラの土台 T1 と取りこぼしの分け方 T3)

Codex は終了コード 0 で終わり、128,683 トークンを使った。major 3 件、critical 0 件で、3 件とも `KT/tests/replay.rs` の再生の作りについての指摘。製品のコード(`RenderEstimate`、`StartPlan`、misses、VRR の取りこぼしの基準)には確かな不具合はないという Codex の結論に同意する。3 件を確かめるため、`replay.rs`、`start.rs`、`estimate.rs` を Python に写してスクラッチパッドで回した。この写しは EXPECTED(余裕 0.5、1、1.5、2 ms でそれぞれ (1494,23,891,26,3)、(1494,23,452,23,0)、(1494,23,45,23,0)、(1494,23,4,23,0))と J-1624 の 493/1494 を同じ数で出した。その上で各指摘の条件を数えると、見本ではどれも 0 件だった: (1) 先のフリップから出した due と、過去だけから出した flip_before+refresh の差は 0/1494(見本は FakeScanout の一定の間隔で作った vblank で、間隔はちょうど 6,944,444 ns)。(2) due<=now で飛ばすフレームは 0。期待のフリップでないのは最初の 5 フレームだけ。(3) 遅らせたフレームのうち、保たれた目標が期待の vblank より後のものは 0(推定が refresh 以上のフレームは余裕 1 ms で 405 あるが、どれも NoHeadroom ですぐ描く)。このため EXPECTED、余裕 1 ms の選び、J-1624 の根拠の数はそのまま成り立つ。3 件とも major から minor に下げる。ただし、実機の stats(S7a、S8、S9a)を `replay_stats_files` で回して余裕を較正し直す前には直すべき、再生の忠実さの欠けである。C3-2 の Codex の主な例(描き始めが期限の後のフレームで AfterMiss が出るはず)は誤り: 本物の時計ならそのフレームの目標は次の vblank になり、`StartPlan` は取りこぼしと判じない。cp-m5a-p-review にも、波 1 の T2 への引き継ぎ(m5a-plan 5 章の T の状態の注)にも、再生の直しはない。どれも重複ではない。

| ID | Codex の重さ | 判定 | 重さ | 要点 | 確かめ | 直し(試験から書く) | ユーザーの判断 |
|---|---|---|---|---|---|---|---|
| C3-1 | major | 確か | minor(下げた) | 再生の時計の目標 due を今のフレームの先の flip から出している。refresh もファイル全体の中央値 | Python の写しは EXPECTED と 493/1494 を同じ数で出した。due と flip_before+refresh の差は 0/1494(FakeScanout の vblank の間隔が 6,944,444 ns ちょうど)なので、見本の数は変わらない。効くのは実機の stats だけ | 先の flip だけが違う 2 つの入力で計画が一致する試験を書く → 目標を flip_before+refresh にし、refresh はモードの値として渡す。採点にだけ実の flip を使う。J-1645 に注を足す | 不要(J-1645 は A の判断) |
| C3-2 | major | 確か(一部は取り下げ) | minor(下げた) | 期待のフリップでないフレームと due<=now のフレームが decide と shown を飛ばし、AfterMiss と modeset の切りが抜ける | 構造の指摘は正しい。ただし due<=now のフレームで AfterMiss が出るべきという Codex の例は誤り(本物の時計の目標は次の vblank で、`StartPlan` は取りこぼしと判じない)。見本では due<=now は 0、期待のフリップでないのは最初の 5 フレームだけ | modeset の後が Cold に数えられる試験と、アイドルの後の取りこぼしの次が AfterMiss に数えられる試験を書く → すべてのフレームについて計画と shown を呼び、数えるのは期待のフリップだけにする。modeset で `cut(ModeChanged)` と `change(Mode)` を呼ぶ | 不要 |
| C3-3 | major | 確か | minor(下げた) | 新しい取りこぼしを cost>estimate で判じるので、目標が保たれて期待の vblank より後になったときに数え漏らす | 推定が refresh 以上のフレームは余裕 1 ms で 405 あるが、遅らせたフレームで目標が due より後のものはどの余裕でも 0。ready で採点し直しても EXPECTED は同じ | 「大きな最大が窓から抜ける → 推定が下がる」の並びで new_misses が 1 以上になる試験を書く → start+cost と期待の vblank で比べ、J-1626 の missed\|\|late は保つ | 不要 |

まとめ: 3 件とも再生の忠実さについての指摘で、製品のコードには確かな不具合はない。見本(Z14 の baseline3、FakeScanout)ではどれも数を変えないので、EXPECTED、余裕 1 ms(`ESTIMATE_MARGIN`)の選び、J-1624 の 493/1494 はそのまま成り立つ。S9a などで実機の stats を `replay_stats_files` で回して余裕を較正し直す前に、3 件をまとめて直すのがよい。

### 3.4 C4(EDID の VRR の範囲 V1、KMS の操作の順と原子の計画 X0)

Codex は exit 0 で終わった(141,725 トークン)。C4.md は 100 行で、major 1 件、minor 3 件、critical はない。Codex は読むだけで、ビルド、試験、GPU と KMS の操作はしていない。4 件とも 1bfaa85 のコード(`kms_order.rs`、`kms_order/l2_tests.rs`、`edid/vrr.rs` と `tests.rs` の helper の一覧、`fake_tty.rs` の snapshot、refusal、`apply_to`、`fake_color_kms.rs`、`atomic_plan.rs` が読む値)と照らした。設計の文書(m5a-plan の 4.8、4.11、X の表、波の表、V1X0 の記録)、judgment-log の 30.5(J-1650–J-1671)、cp-m5a-p-review とも照らした。仕組みは 4 件とも確かだった。そのうえで C4-1 は重複にし、major から minor に下げた: X1 の行(波 3)が「TEST と当ての間の hotplug で Stale」の L2 をそのまま持っている。当てはまだなく、`KmsOrder` も製品から呼ばれない(`dead_code` の expect)。J-1663 で TEST と当ては 1 つの番の中で続けて行うので、今は窓がない。C4-2 の Codex の直し(`at != end` なら Err)はそのままだと誤りになる: DisplayID の section の中にある 0 の詰め物(edid-decode が padding として読む)の長さが 3 の倍数でないと、本物のモニタの EDID を断ってしまう。0 でない端だけを断る形にした。

| ID | Codex の重さ | 判定 | 重さ | 指摘 | 場所 | 直し |
|---|---|---|---|---|---|---|
| C4-1 | major | 重複(X1 の L2「TEST と当ての間の hotplug で Stale」と重なる。波 3) | minor(下げた。当てがまだなく、J-1663 で TEST と当ては 1 つの番の中で続けて行うので、今は窓がない) | 4.11 の「TEST と当ての間の hotplug」を X0 の L2 が試していない。番の中で `hotplugged()` が呼ばれても `configured(true)` は世代を見ない | `kms_order.rs:199`、`l2_tests.rs:160`、`:282` | X1 で試験を先に書く(TEST が通る → hotplugged → 当ての前の確かめ、で Stale、当てなし、modeset 0)。`KmsOrder::before_apply` を足し、apply の入口で呼ぶ。4.11 の X0 の注に「この L2 は X1 へ」と書き足す |
| C4-2 | minor | 確か | minor | DisplayID の section の末尾にある 1 から 2 バイトの、0 でない不完全な block header を受け入れる(doc の「越える block は断る」と食い違う。カーネルと同じく前の範囲を使うので、害は小さい) | `edid/vrr.rs:182`、`:206` | 試験を先に書く。0 でない端は `BrokenDisplayId`、0 だけの端は padding として通す。Codex の `at != end` なら Err、はそのままでは 0 の詰め物を断るので使わない |
| C4-3 | minor | 確か | minor | FakeKms の PixelRate は割ってから比べるので、上限を 1 Mpixel/s 未満だけ超える構成が通る(1080p60 が上限 124 で通る) | `testkit/fake_tty.rs:523-529` | 試験を先に書く(124 で EINVAL、125 で Ok、ちょうど上限で Ok)。`rate > max_mpixels.saturating_mul(1e9)` で比べる(u64 で足りる) |
| C4-4 | minor | 確か | minor | FakeKms の snapshot が connector の色(Colorspace、HDR metadata、max bpc、link-status)をいつも SDR の既定値で返し、FakeColorKms に書いた値を映さない(CRTC の LUT とは食い違う。plan は読まないので、今は害がない) | `testkit/fake_tty.rs:394-409`、`:436`、`:708-725` | 試験を先に書く(HDR を当てた後の snapshot、Bad の link-status、SDR の終わりの状態)。値を `color.value(connector, prop).unwrap_or(既定)` で読む |

## 4. 直し(試験を先に)

どれも赤を先に見た。赤の記録は下の場所。

- **C2-1**(束 C2 の直しの作業者。作業木 `target/wt-m5a-cp1-fix-C2`。判断 31.2 の J-1698–J-1714。J-1595 と J-1607 を改めた): `output::planes::decide` は primary の候補の判定が `Try` のときだけ `PlaneFlags.primary` を立てる(`core/output/planes.rs` の `scanout`。候補の判定に使う許しは `primary_allowed` と名を改めた)。表 1.2 の行 8(NoCandidate)は旗を立てず、行 3(Locked)は lock の面が `Try` のときだけ、行 9 は候補が表 1.3 を通ったときだけ。理由の列は変えない。overlay の旗は変えない(Smithay は overlay で `Kind` を見る)。Smithay は変えない。FakeScanout の primary の規則(`core/testkit/fake_scanout.rs` の `Assignment::of`)は Smithay の選びに合わせた: 残る見える要素の最後(出力を不透明に覆ういちばん前の見える要素、なければいちばん後ろの見える要素)で、クライアントのバッファを持ち、前に描く要素がないもの。種類と大きさは見ない(偽物のクリア色は `KmsScanout` と同じ不透明の黒)。偽物が切るのは 1 つで出力を覆う要素の後ろだけで、前の要素が合わせて隠す要素は試験が `set_skipped` で注入する(ADR-028 決定 7。見直しの J-1713)。試験: `plane_tests.rs` に `the_primary_plane_takes_the_last_element_left_whatever_its_kind_and_size`("kind" の場合を置き換えた)、"size" の場合を "behind" に、L2 `decide_keeps_the_primary_plane_off_without_a_tried_primary_candidate`(`decide` の旗を偽物に渡す。候補なし、断った候補、overlay だけの候補の 3 つの場合で primary が取られず、最後に `Try` の候補が取られる)。`planes/tests.rs` に L0 `the_primary_flag_rises_only_with_a_tried_primary_candidate`、表の行と lock と塞がれた面の試験を改め、I8 は「primary の旗 ⇔ 候補が `Try`、そのとき理由は `Locked` か `Allowed`」。ゴールデン(`crates/kokewm-core/tests/golden/planes.txt`)は書き直し、変わった 552 行はどれも `P` から `-` だけで、`P` が残る 24 行はどれも判定 `Try`(見直しが別に確かめた)。赤は 3 段(試験だけで L0 4 本と偽物の新しい試験が赤、L2 は前の偽物では `Kind` で取らないので空振り。偽物を直すと L2 が 3 つの場合とも赤。方針を直して緑): `target/m5a/cp1-fix/red/C2-1/`。文書: m5a-tables 1.2 の行 3、8、9 と 1.2–1.4 の注、ADR-028 決定 4 と 5 の注、m5a-plan 5 章の D の注、architecture.md、`PlaneFlags` の doc。**D3 へ**: primary の候補にするのは、不透明な領域が出力を覆い、前の要素の不透明な領域が(1 つでも合わせてでも)出力を覆わない surface だけ(J-1706)。L2 は上の L2 の形で書き、前の要素が合わせて覆う場合は `set_skipped` を注入する(m5a-tables 1.3 の注)。
- **見直し**(束 C2): 通す。Smithay の `try_assign_primary_plane`(`:2967-3010`)が `Kind` を見ず、旗(`ALLOW_PRIMARY_PLANE_SCANOUT{,_ANY}`)とプレーンの状態と形式と underlay だけを見ることを確かめた。直したのは文書と試験の注だけ(偽物のモジュールの文書の遮りの範囲、m5a-tables 1.3 の C2-1 の注、L2 の「候補なし」の場面の注。J-1713、J-1714)。
- **K0 の minor**(git の外の木 `target/m5a/kms-probe/`。判断 31.1 の J-1680–J-1697。J-1357、J-1516、J-1361 を改めた。差分は `target/m5a/k0fix/k0-minors.diff`、記録は `target/m5a/k0fix/k0-minors.md`): **K0-7**(seat の事象は 1 回の起床を全部読んでから最後の enable / disable で決める。disable は毎回すぐ ack し、起床の終わりに seat が入っていれば装置を開き直す。始めと pause で同じ `SessionGate::settle`。始めの [enable, disable] は KMS の呼びを出さない。pause の間の signal と enable は戻してから抜ける)、**K0-3**(`src/pid_file.rs` の `RunPidFile`。新しく作り、終わりに消す。動いている探りのファイルがあれば seat の前にコード 1 で止め、殺された回の残りは置き換える。書けなければコード 1)、**K0-12**(Esc を持つキーボードを数え、0 なら何も読まず変えずに止める。数は `k0.json` と `k0.log` に)、**K0-9**(VT に戻った後の絵の戻しを装置が断ったら、段を止めて restore へ。権限の誤りは今までどおり pause に任せる)、**K0-11**(restore の後に戻しの要求の全部の値を読み戻して比べ、違えば「戻した」の項を落とす。CRTC が持つ blob に数えるのは restore 自身の mode の blob だけ)、**K0-2**(restore の失敗か読み戻しの食い違いで、要約に `RESTORE FAILED: … Go back to the desktop with Ctrl+Alt+F<its VT>` の行)。単体の試験は 56 本から 71 本(新しい 15 本は直す前に落ちた。赤は `target/m5a/k0fix/red/K0-minors/`。赤の木は写しで作って消した)。clippy(`-D warnings`)、`fmt --check`、`--dry-run` は通った(`target/m5a/k0fix/minors/`)。S9a の探り `target/m5a/s9a/bin/kms-probe` を同じ形(release、offline)で作り直し、sha256 は `682efc52b7558e412bac06f586378fa5fc16ae276aefb68559275d9af473af3c`(前の物は `target/m5a/k0fix/kms-probe.before-k0minors.bin`、隣の `kms-probe.sha256` も改めた)。手順書 `target/m5a/s9a/procedure.md`(前の写しは `target/m5a/k0fix/procedure.before-k0minors.md`): 前に `cat /proc/sys/kernel/sysrq` が `1` であること、始めの命令は `timeout --signal=TERM --kill-after=15s 15m bin/kms-probe --out k0; echo $?`、seat と読みの段の行に「Esc のキーボードがなければ何も変えずに止まる」、5 は終わりのコードで次へ進むかを決める(下の表)、止め方は pid の `/proc/$p/exe` が探りであることを確かめてから TERM、固まったら外側の timeout が最後の守り。どれも実機の `/dev/dri` と seat には触れていない(単体の試験、clippy、fmt、`--dry-run` だけ)。

| 終わりのコードと印 | 次 |
|---|---|
| `0` | 進む |
| `3` で `RESTORE FAILED` の行がなく、画面が始めの絵に戻った | 進む |
| `4` で DP-2 が一度も灰にならず、restore が `skipped (stopped before any change` | 進む |
| `1`(seat を取る前に止まった) | 進む |
| DP-2 が灰になった後の `4`、`124`、`137`、`101`、`RESTORE FAILED` の行、画面が戻らない | Wayfire に戻り、知らせ、baseline を飛ばす |

K0 の作業者の自分の見直し(読むだけ、コードの直しは要らない): 画面を悪い状態に残しうる道は、restore を断られたとき(DP-2 が黒。`RESTORE FAILED` の行と 5 の表で Wayfire に戻る)、restore なしの終わり(panic、手か timeout の `kill -KILL`、カーネルの中の固まり。DP-2 が黒か 144 Hz のまま。101 と 137 は「戻る」の側。KILL も効かない固まりは Alt+SysRq+R と Wayfire の VT への切り替えだけ)、pause の間の終わり(装置に触れない。Wayfire が書き直していないプレーンの探りの FB はカーネルが切り、Wayfire の次のフレームが直す)、K0-4(VT の往復の間に Wayfire が書いた gamma、CTM、HDR は戻さない。見た目だけ)、K0-5(VT3 の始めの絵が Wayfire の FB だったら往復の後に消えている。戻しも restore も断られ、最初の道になる)、pause に時間の限りがない(外側の 15 分が限る。124 はいつも「進まない」で、安全の側に倒れる)。**5 の表は CP-M5a-P の仕分けの「0/3 で戻せたときだけ」を広げた**(`4` の装置に触れない止まりと `1`。J-1688)。ユーザーに確かめてもらう候補(6 章)。

## 5. 統合と門

当てた順は C2 だけ(1bfaa85 の上の patch を `git apply --3way`。K0 の minor の文書は先に主の作業木にあった)。判断の番号は judgment-log 31 章に割り直した: K0 の minor は 29.8 から 31.1 に移し(番号は J-1680–J-1697 のまま)、束 C2 は J-1698–J-1714(31.2)、統合は 31.3 の J-1715–J-1719。衝突はなかった(judgment-log は手で組んだ)。同じコミットに、S8 のビルド 41dcbfd の全部の e2e の 3 回目(通った記録。m4-plan の 2026-10-15 の追記)を書いた。

門(主の作業木、`target/m5a/wave2/integ1/`): `check.sh` は全部の段が通った(試験 4212、失敗 0、無視 16)。`check-cs.sh` は通った(C# 379)。`check-gpu.sh --tier full --no-fail-fast` は GPU の試験 3630 が全部通り(無視 22)、e2e は 491 が全部、重い e2e 10 本が全部通った。回し直しはない。指紋は前後で変わらない(J-1719)。

## 6. 後に回したものと開いた項

- **次の直しの波**(minor。小さいので CP-M5a-2 の前か同じ直しの波で、試験を先に): C1-1(effects-run の成果物の根を記録ごとに)、C1-2(ネストの上限で押し出したフレームの L2)、C2-2(偽物は primary を断られても overlay を試す)、C2-3(偽物の半透明の候補と不透明な領域での遮り)、C4-2(DisplayID の 0 でない端を断る)、C4-3(FakeKms の PixelRate を割らずに比べる)、C4-4(FakeKms の snapshot が connector の色を映す)。
  - 状態(2026-10-15、M5a の波 3 の作業者 MIN): この 7 件と C1-3 を試験を先に直した(m5a-plan の波 3 の MIN の追記、judgment-log 34 章の MIN の節)。C4-1 は X1 に渡した(下)。
- **C3-1、C3-2、C3-3**(minor、T2 か S9a の後): 実機の stats で余裕を較正し直す前に、再生の目標を過去だけから出し、全部のフレームで計画と shown を呼び、取りこぼしを start+cost と期待の vblank で判じる。
  - 注(2026-10-15、M5a の波 3 の作業者 V4): **閉じた**(試験を先に。赤は `target/m5a/wave3/red/V4-C3/`)。`crates/koke-timing/tests/replay.rs`: どのフレームも、描き始めの後の最初の vblank(前のフリップの格子、モードの refresh)を目標に計画し、自分のフリップを読まない(C3-1。`a_frames_plan_reads_no_flip_after_its_start`。実機の stats の refresh は計画したフレームの行の `refresh=fixed interval=`、なければフリップの間隔の中央値で代え、表にどちらかを書く。`the_mode_refresh_is_what_the_planned_lines_tell`)。期待のフリップでないフレームも計画して `shown` に見せ、modeset で `cut(ModeChanged)` と `change(Mode)`(C3-2。`the_frame_after_a_modeset_is_cold`、`a_miss_after_an_idle_flip_starts_the_next_frame_at_once`)。遅らせたフレームは描き始め + 自分の費用の後の最初の vblank(予測なしで見えた時刻より早くしない)に見えたとして、期待の vblank + refresh / 2 より後なら取りこぼし(C3-3。`a_frame_delayed_past_its_vblank_by_a_kept_target_is_a_new_miss`)。見本の EXPECTED と余裕 1 ms の選びは変わらない(L0 `the_replay_of_z14_chooses_the_margin` が通る)。ADR-006 の追記「M5a の波 3 の V4 と CP-M5a-1 の C3」の 4、判断は judgment-log の波 3 の V4。
- **C4-1**(重複、X1): TEST と当ての間の hotplug で `Stale` になる L2 と `KmsOrder::before_apply`。
  - 注(2026-10-15、M5a の波 3 の X1): 直した(`KmsOrder::before_apply`、`TtyConfiguration::apply` の入口。L0 `an_apply_after_the_generation_went_on_is_stale`、L2 `a_hotplug_between_the_test_and_the_apply_makes_it_stale`。J-1980)。m5a-plan 4.11 の X1 の注。
- **C1-3**(minor、後に回す): sandbox の残骸の試験の `ROOTS` の前提。
- **D3 へ**(C2-1 の渡し。J-1706、J-1713): primary の候補の不透明と前の要素の条件。波 2 の D3 は 1bfaa85 の上で作ったので、この渡しを受けていない(m5a-plan の波 2 の統合の追記と CP-M5a-2 の開いた項)。
- **K0 の残り**: K0-4、K0-5、K0-6、K0-8 は S9a の結果で要ると分かったら直す。K0 の 5 の表(進む条件を `4` の触れない止まりと `1` に広げた。J-1688)はユーザーに確かめてもらう候補。
- **Codex の見直し**: この直しの差分(C2-1、K0 の minor)は Codex に見せていない(作業と統合の指示が Codex とほかのモデルを禁じる)。CP-M5a-2 の見直しに含める。
