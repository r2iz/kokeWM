# CP-M5a-P の Codex の見直し(記録)

- ステータス: 記録(2026-10-15、直しの波と、M5a の波 1 の作業者 FLK と一緒の統合の時点)。束 P1、P2、P3、K0 の見直し、仕分け、直しの波(作業者 P1、P2、CP と、git の外の K0 の直し)、統合(1 つ目のコミット「CP-M5a-P fixes and test-harness fixes」。99ef3bd の上)と門まで。
- 範囲: ブランチ `m3` の 0a233a2..99ef3bd(M5a の A0 と A1、P0–P3 と CP-M5a-P の統合)と、git の外の K0 の探り(`target/m5a/kms-probe/`)とその S9a の手順書(`target/m5a/s9a/procedure.md`)。
- 元の記録(どれも git の外。ここには要点と ID だけを書き、Codex の答えそのものは写さない): Codex の答え `target/codex-review/cp-m5a-p/<束>.md`(と `.err`、`.exit`)、その仕分け(統合の指示に写したもの)、直しの作業者と見直しの報告(統合の指示)、赤の記録(`target/m5a/cpp-fix/red/`、`target/m5a/k0fix/red/K0-10/`)、patch(`target/m5a/cpp-fix/P1.patch`、`P2.patch`、`CP.patch`。K0 は `target/m5a/k0fix/k0-10.diff`)、門のログ(`target/m5a/cpp-fix/P1-logs/`、`P2-logs/`、`CP-logs/`、`target/m5a/k0fix/gates.log`)、統合のログ(`target/m5a/wave1/integ1/`)。
- 判断: `docs/design/judgment-log.md` の 29 章(K0 は 29.1 の J-1512–J-1519、P1 は 29.2 の J-1520–J-1529、P2 は 29.3 の J-1530–J-1537、CP は 29.4 の J-1538–J-1545、統合は 29.7 の J-1562 から)。
- 略: `core/` = `crates/kokewm-core/src/`、`SU/` = `third_party/smithay/src/`。判定と重さの言葉は M2 の記録(`docs/design/m2-codex-review.md` の 4 章)と同じ。束の名は Codex に渡した束の名で、直しの作業者の名(P1、P2、CP)とは別(束 P1 は P2 の patch 13、束 P2 は P0、束 P3 は P1–P3 のスパイクの結論を見た)。

## 0. 要約

- **回した**: P1、P2、P3、K0 の 4 つの束。4 つとも終了コード 0 で、1 回で完了した(再試行なし)。Codex は読むだけで、ビルド、試験、GPU と KMS の操作は何もしていない。
- **指摘**: Codex は 20 件(critical 3、major 14、minor 3)。仕分けの後は critical 0、major 4、minor 16。判定は 20 件とも確か(一部を取り下げたものは K0 の表に書いた)。束をまたぐ重複はないが、P1-1(束 P1)と P3-2(束 P3)は同じ穴(ダメージのない出力で用意した VRR の値が KMS に届かない)を Smithay の側と kokeWM の presenter の側から見たもの。
- **確かな major**(4 件。**4 件とも閉じた**): P1-1(Smithay の patch 13 で VRR だけが変わるフレームが空として捨てられる)、P2-1(ネストのホストの順の外の presented と discarded が古いフレームの feedback を捨てる。P2-2 と一緒に)、P3-2(VRR だけを用意したダメージのない出力に値を運ぶフレームがない)、K0-10(K0 の探りが、読めなかった mode から組んだ戻しの要求を TEST しないまま setup の modeset を始める)。
- **minor**(16 件): P2-2 は P2-1 と同じ直しで閉じた。ほかは後に回した(6 章)。P3-1、P3-3、P3-4 は V2 と X1 に渡し、P1-2 は patch 13 のユーザーの承認の前に直す。K0 の 11 件のうち手軽な 4 件(K0-12、K0-3、K0-1、K0-7)は S9a の前に直すのがよい。
- **今の製品で表に出るもの**: P2-1 だけ(ネストで、ホストが commit の順の外で presented / discarded を言うとき、古いフレームの feedback が誤って discarded になる)。VRR の 2 件は、まだ誰も `try_vrr` を呼ばない(V2 が呼ぶまで VRR_ENABLED はいつも偽)ので今の動作に効かない。K0 は git の外の探りで、S9a の前に直した。
- **ユーザーに聞くこと**: 指摘の直しのどれもユーザーの決定に触れない。patch 13 は P1-1 の直しで中身が増えた。ADR-002 決定 4 のユーザーの承認は patch 9–12 と一緒に聞く(前のまま)。

## 1. 束の記録

| 束 | 中身 | モデル | tokens | Codex の重さ(critical / major / minor) | 仕分けの後 | 判定(確か / 推測 / 取り下げ / 重複) |
|---|---|---|---|---|---|---|
| P1 | P2 の Smithay の patch 13(非 modeset だけの VRR)と、上げた 12 の upstream コミットへの patch 1–12 の当て直し | gpt-6.1-sol、medium | 142,683 | 0 / 1 / 1 | 0 / 1 / 1 | 2 / 0 / 0 / 0 |
| P2 | P0(表示のフレームの ID) | gpt-6.1-sol、medium | 148,535 | 0 / 1 / 1 | 0 / 1 / 1 | 2 / 0 / 0 / 0 |
| P3 | P1–P3 のスパイクの結論と、それを受ける V2 と X1 の形 | gpt-6.1-sol、medium | 181,634 | 0 / 3 / 1 | 0 / 1 / 3 | 4 / 0 / 0 / 0 |
| K0 | K0 の探り(git の外)と S9a の手順書 | gpt-6.1-sol、medium、fast | 195,204 | 3 / 9 / 0 | 0 / 1 / 11 | 12 / 0 / 0 / 0 |
| 計 | — | — | 668,056 | 3 / 14 / 3 | 0 / 4 / 16 | 20 / 0 / 0 / 0 |

## 2. 仕分けの規則

CP-M4-4 の記録(`docs/design/cp-m4-4-review.md`)の 2 章と同じ。どの指摘も 99ef3bd のコード(`git show 99ef3bd:<path>`。K0 は git の外の木の源)で機構を確かめた。重さは今の製品で届くか、起きる時間の窓と見え方で決めた。まだ呼ばれない口(V2 が呼ぶ `try_vrr`)の穴は、呼ばれた時に計画の受け入れ(OnDemand の抜け)を壊すなら major のままにした(P1-1、P3-2)。K0 はこのマシンの事実(seat は systemd-logind で seatd なし、`kernel.sysrq=1`、fbdev の i915drmfb、Wayfire 0.11 は wlroots 0.20.2 で activate の時に DRM の装置を戻す、`pid_max=4194304`)と照らし、害の筋書きがこのマシンで起きないものは下げた。Codex のコードの案はそのまま使わなかった。

## 3. 各束の仕分けの表

### 3.1 P1(P2 の Smithay の patch 13)

Codex は exit 0 で、P1.md(59 行)を書いて終わった。major 1 件と minor 1 件で、どちらも patch 13 の中にある。critical はない。どちらの所見も 99ef3bd のコードで確かめた(`SU/backend/drm/compositor/mod.rs`、`surface/atomic.rs`、`surface/mod.rs`、kokeWM の側では `core/output/drm/kms.rs`、`core/output/vrr/tests.rs`、`core/testkit/fake_scanout.rs`)。今は何も `try_vrr` を呼んでいない(ADR-002。V2 が呼ぶまで VRR_ENABLED はいつも偽)ので、どちらも今の動作には効かない、という Codex の留保は正しい。補足が 2 つある。P1-1 は Codex の想定よりやや重い。V2 の消灯は 500 ms の debounce の後で、たいてい静止画面で起きる。さらに `SKIP_CURSOR_ONLY_UPDATES` を使うと、カーソルが動いても VRR の変化は運ばれない(kokeWM は今そのフラグを使っていない)。P1-2 は `DrmCompositor` 経由ではほぼ起きない。`render_frame` の `test_state` が同じ要求を組み立てるので、組み立ての誤りはそこで先に出る。起きるのは `DrmSurface` を直接使う場合だけ。

| ID | Codex | 判定 | 重さ | 要点 | 直し方 |
|---|---|---|---|---|---|
| P1-1 | major | 確か | major(変えず) | Smithay の patch 13 で、`try_vrr_without_modeset` が `Prepared` になっても `commit_pending()` は偽のまま。静止画面では `render_frame` の `PreparedFrame::is_empty` が真になり、`next_frame` は保存されず、`queue_frame` は `EmptyFrame` を返す。用意した VRR はどの page flip にも乗らない。OnDemand の抜けは 500 ms の debounce の後で、たいてい静止画面なので届かない。`SKIP_CURSOR_ONLY_UPDATES` を使えば、カーソルの動きでも届かない。FakeScanout も同じ規則を写しているうえ、試験の draw が毎回 damage を作るので見逃していた。今は誰も呼ばない(V2)ので、実害は V2 から | 試験を先に書く。L2 で、damage なしの再描画の後でも queue が成功し、modeset なしで VRR が運ばれることを確かめる。Smithay の側では、まだ運ばれていない値の問い合わせを試験する。実装は `PreparedFrame` に `crtc_change` を足し、`is_empty` は `!crtc_change` を見る。`crtc_change` のときはカーソルを skip しない。FakeScanout の draw にも同じ条件を写す。`commit_pending` は真に戻さない。try は `render_frame` の前に呼ぶ、と文書に書き、ADR-002 と ADR-028 の注も直す |
| P1-2 | minor | 確か | minor(変えず) | `page_flip` と `commit` で要求の組み立て(`build_request?` と `req.build()?`)が失敗すると、settle を通らずに return する。`pending.vrr` と `vrr_prepared` が残り、API の文書「失敗した flip と commit は値を戻す」と食い違う。`DrmCompositor` 経由では `test_state` が先に同じ組み立てをするので、ほぼ起きない | 組み立てから ioctl までを 1 つの Result にまとめ、確定を 1 か所に集める。commit では TEST、組み立て、ioctl の 3 つの失敗をまとめる。組み立ての誤りの後に値が戻ることを試験する。P1-1 と同じ束で直す(この波では直していない。6 章) |
| (問題なし) | — | — | — | Codex が問題なしとしたもの。上げた 12 の upstream コミットへの patch 1–12 の当て直し、IME と VK の迂回、破棄時の modifiers、grab への keymap、`missing_capability`、弱参照、`with_grab`、tablet、`WeakLoopHandle`、`EINVAL` で `Refused` になり ALLOW_MODESET に進まない処理 | なし |

### 3.2 P2(P0: 表示のフレームの ID)

Codex は exit 0(gpt-6.1-sol、148,535 トークン)で、major 1 件と minor 1 件を挙げた。読んだだけで、ビルド、試験、GPU の仕事はしていない。2 件とも 99ef3bd(`core/app/nested.rs` の 378–420 行と 795–815 行、`core/app/presentation.rs` の 107–210 行、`core/backend/nested/host.rs` の 1–30 行と 1000–1010 行、`SU/wayland/presentation/mod.rs` の 315–335 行)と 0a233a2 からの差分で確かめた。2 件は互いに依る: ネストの道が feedback をちょうど同じものだけ取るようにする(P2-1 の直し)と、古い組を掃く者がいなくなるので、上限での discard(P2-2 の直し)を一緒に入れないと、持つ feedback が上限なく増える。P2-1 の一部は P0 で入った退行(P0 の前は、B に client の feedback がない `Discarded(B)` は A に触れなかった)。B 自身の feedback が `take_through` で A も discarded にする部分は P0 の前からある。

| ID | Codex | 判定 | 重さ | 要点 | 直し(試験を先に) | ユーザー判断 |
|---|---|---|---|---|---|---|
| P2-1 | major | 確か | major(変えず) | `told()` の `drain(..at)` が、新しい commit の `Discarded`(supersede。Smithay や wlroots は次の commit で即 discard する)や、複数出力のホストでの順不同の `Presented` を受けたとき、まだ提示待ちの古いフレームの対応まで消す。その後に届く `Presented(A)` は捨てられ、A の feedback は後で誤って discarded になる。`take_through` も古い feedback を巻き込む。drain の部分は P0 で入った退行で、`take_through` の部分は以前からある。J-1445 の「ホストは commit の順に言う」はプロトコルが保証していない | commit と `FrameId` の対応を独立した型(`HostCommitFrames`)に切り出し、完全一致の 1 件だけを取り出す。`Presentation::take_one` と `frame_shown_one` / `frame_discarded_one` を足し、ネストからだけ使う(TTY と headless は `take_through` のまま)。先に書く試験: A、B、C を commit し、B を discarded、A を presented、C を presented の順で通知する。B に feedback がある場合とない場合の両方で、A が正しい時刻で presented になることを確かめる。J-1445 も改める | 不要 |
| P2-2 | minor | 確か | minor(変えず) | 64 件の上限で対応だけを `pop_front` し、そのフレームの client feedback が `in_flight` に残る。今は後続の `take_through` が偶然回収している。P2-1 の修正後は誰も回収しなくなり、上限なく増えるので、P2-1 と同時に直す必要がある | `committed()` が上限で押し出した `FrameId` を返し、呼び出し側がそれを `frame_discarded_one` に渡す。先に書く試験: 65 件目で最古のフレームが一度だけ discarded になり、遅れて届いたホストの通知で二重に通知されないことを確かめる。J-1445 に上限超過時の扱いを明記する | 不要 |

### 3.3 P3(P1–P3 のスパイクの結論。コードの直しは V2 と X1 に渡す)

Codex は exit 0 で、P3.md(106 行)を残した(gpt-6.1-sol、181,634 トークン)。読んだのは差分 0a233a2..99ef3bd とその周りだけで、ビルド、試験、GPU と KMS の実行はしていない。4 件とも 99ef3bd の Smithay の写し(`compositor/mod.rs`、`surface/atomic.rs`)、kokeWM の `vrr.rs`、`kms.rs`、`drm.rs`、`fake_scanout.rs`、`vrr/tests.rs`、`docs/research/evidence/m5a-p/P3.md` の記録、git の外の試作 `p3_spike.rs` と照らした。仕組みは 4 件とも確かだった。重さは 3 件を下げた。P3-1 は Smithay が比べる前の状態が `pending_frame` か `current_frame`、つまりカーネルの今の状態で、CRTC だけの TEST もそれに対して行うため。カーソルを動かすだけのフレームは VRR と関係なく、Smithay が元から TEST しない。P3-3 は最初の描画の失敗という異常の道だけの話で、Smithay の modeset の commit は先に CRTC ごとの TEST_ONLY|ALLOW_MODESET をする。P3-4 は Codex 自身が minor とした。P3-2 だけを major のまま残した。

| ID | Codex | 判定 | 重さ | 要点 | 直し(渡す先) |
|---|---|---|---|---|---|
| P3-1 | major | 確か | minor(下げた) | Smithay は互換の面と、カーソルを動かすだけのフレームで TEST を飛ばし、その判定は VRR を見ない。だから「`render_frame` の前に試せば面の TEST が新しい VRR を含む」は TEST が起きたときだけの話。ただし比べる前の状態はカーネルの今の状態で、CRTC だけの TEST もそれに対して行う。カーソルの移動は元から TEST しない。断られても flip が失敗して値が戻るだけ | ADR-028 の追記の 3 と J-1507 の文を改める。V2 の L2 に「VRR の切り替えとカーソルだけのフレーム、または同じ面の別のバッファ」と「組み合わせだけを断る偽のデバイス」の試験を足す。続けて断られたら `try_vrr` を休む。Smithay の patch は S9-1 で断りが出たときの予備(V2) |
| P3-2 | major | 確か | major | VRR だけを用意したフレームは空なので、Smithay は `EmptyFrame` を返し、kokeWM の present は `Skipped` を返す。止まった画面では値が出ず、500 ms の期限で切っても VRR は点いたまま残る。報告する状態も実際の画面と食い違う。試験の Rig は毎回 commit を進めるので、この道を見ていない | 試験を先に書く: 同じ場面で `Skipped` → `try_vrr` が `Prepared` → 次の present が `Queued`、modeset は偽、flip の後の値が新しい。実装: 値を変えた `Prepared` で `composite_next` を求め、その出力のフレームを予約する。GPU の仕事なしに出し直す案は patch が要るので予備(V2) |
| P3-3 | major | 確か | minor(下げた) | `Handed` は準備の BO を 1 回渡したことしか示さない。最初の描画の失敗でも `reset_buffers` が走るので、P3.md の 2 の 5「どれも最初のフレームの後」は誤り。ただ、代わりの BO も同じ fourcc、修飾子、大きさで、Smithay の modeset の commit は先に CRTC ごとの TEST をするので、害は小さい | P3.md の 2 の 5 と 6 を改める。X1 の L2 で「最初の draw が失敗したら、次のフレームの BO は準備のものと違い、それが記録される」を確かめる。最初のフレームの BO の照らしは WARN にし、上げの照らしの一覧に `Handed` と別の項として足す。prepare からのやり直しはおすすめしない(X1) |
| P3-4 | minor | 確か | minor | inactive の `queue_frame` はフレームを取る前に返り、settle を通らないので、用意した値が残る。ただ、セッションが戻ると resume(`reset_state`)が値を落とすので、今の結線では害がない。doc の言い過ぎ | `vrr.rs` の `Prepared` の doc を正確にする。用意 → inactive → queue が断られる → resume → フレーム、の試験を足す。production の Smithay は変えない(V2 の前) |

### 3.4 K0(K0 の探りと S9a の手順書。git の外)

Codex は exit 0(gpt-6.1-sol、service_tier fast、effort medium、195,204 トークン)で、1 回で再試行なし。18 のコマンドはどれも読むだけで、作業木はきれいなまま。stderr にあったのは binary_ninja_mcp の転送の誤りと、無視された設定の鍵の警告だけ。12 件とも源(`ctx.rs`、`seat_host.rs`、`gate.rs`、`runner.rs`、`main.rs`、`snapshot.rs`、`drm_kms.rs`、`device.rs`、`report.rs`、`stages.rs`、`probes/setup.rs`)、`procedure.md`、m5a-plan 3 の 24 と 7.1、`libseat.h` と、このマシンの事実(logind、sysrq=1、i915drmfb、wlroots 0.20.2)と照らした。Codex の critical 3 件はどれも下げた: K0-1 は、信号が pause を終わらせ、pause の外の待ちには全部上限があるので、探りは約 4 分で自分で終わり、SysRq+R、logind の VT の切り替え、`kill -KILL` も効く。K0-2 の FB を外すのは、プロセスの終わりにカーネルの `drm_fb_release` がどのみちすること。K0-3 の 1 回の手順の中の PID の使い回しは無視できる。

| ID | Codex | 判定 | 重さ(変更) | 要旨 | 直し |
|---|---|---|---|---|---|
| K0-1 | critical | 確か(一部取り下げ) | minor(下げた) | 同期の ioctl で固まると TERM も Ctrl+C も効かない。max_s はラベルだけ。「pause の待ちが終わらない」は誤り(pause でも信号で抜け、pause の外の待ちには全部上限がある。キーがなくても約 4 分で自分で終わる)。logind、sysrq=1、wlroots 0.20.2 で抜けられる | 手順書を外側の `timeout --signal=TERM --kill-after=15s 15m` で包む。抜け方の文を直す |
| K0-2 | critical | 確か(害は取り下げ) | minor(下げた) | restore の失敗を見ずに RMFB する。ただ、終わりにカーネルの `drm_fb_release` が同じことをするので、上乗せの害はない | K0-10 で防ぐ。失敗を要約に 1 行出す |
| K0-3 | critical | 確か | minor(下げた) | PID の書き込みの失敗を無視し、ファイルが残る。手順書は確かめずに kill する。ただ `pid_max=4194304` で、使い回しは事実上ない | `RunPidFile`(`create_new`、Drop で消す、失敗なら seat の前に終わる)。kill の前に `/proc/$p/exe` を見る |
| K0-4 | major | 確か | minor(下げた) | gamma、LUT、プレーンとコネクタの属性を保存しない。戻すものの範囲は計画 3 の 24 の決めたこと。探りはこれらを書かず、Wayfire が自分の値を書き直す | 戻さない。読み比べて `residual_diff` に記録するだけ |
| K0-5 | major | 確か | minor(下げた) | 始めの FB を ID で持つだけ。S9a では始めの FB は i915drmfb(カーネルの fbdev)で、往復を越えて残る | restore の前に `still_present` で確かめる。消えた plane は外し、記録する |
| K0-6 | major | 確か | minor(下げた) | wait の失敗と、EACCES のあと disable が来ないときに gate が Active のまま。logind ではマスターが残るので、restore を続けるほうがよい。害はない | gate に `Unknown` を足し、restore は 1 回だけ試す。記録の文を分ける |
| K0-7 | major | 確か(`read_flips` と input の部分は取り下げ) | minor(下げた) | 始めの [Enable, Disable] で Disable を捨てる。pause では [Enable, Disable] で resume の commit を 1 回出す(EACCES で断られる) | 起床の事象を全部見て最後の状態で決める `settle()`。始めと pause で同じものを使う |
| K0-8 | major | 確か | minor(下げた) | paused で終わるときの GBM の Drop が gate の外で動く。fd が BO より先に閉じうる。どちらも GEM の後片付けで、画面は変えない | フィールドの順を直す。paused で終わる道だけ forget |
| K0-9 | major | 確か(revoke の場面は起きない) | minor(下げた) | DRM を開き直さない。logind は DRM の fd を revoke しない(カーネルに仕組みがない)。reassert の失敗は Fail と記録される | reassert が失敗したら Fatal にして restore へ |
| K0-10 | major | 確か | major | mode の読みの失敗を `.ok()` で隠し、ACTIVE=1 / MODE_ID=0 にする。restore の要求を TEST しないまま setup の modeset を始める | 赤の試験 3 つ。blob の読みの失敗を返す。active で mode なしを Err にする。setup の前に restore の TEST_MODESET を走らせ、断られたら変えずに止める |
| K0-11 | major | 確か(一部は K0-6 と K0-7 と重複) | minor(下げた) | restore の合格が commit の戻り値だけ。pause の数は断った呼びの数。held の数え違い | restore の後の topology で base と中身を比べる。held を restore の blob に限る |
| K0-12 | major | 確か(SysRq の部分は取り下げ。sysrq=1) | minor(下げた) | 手順書が復旧を約束し、失敗しても baseline に進ませる | sysrq を前に確かめる。0/3 で、かつ復元が成功したときだけ次へ。ほかは Wayfire に戻って知らせる。止めるのは PID を確かめた形だけ。Esc を持つキーボードを数える |

## 4. 直し(試験を先に)

どれも赤を先に見た。赤の記録は下の場所。

- **P1-1**(作業者 P1。作業木 `target/wt-m5a-cpp-fix-P1`。判断 29.2 の J-1520–J-1529): Smithay の `PreparedFrame` に `crtc_change` を足し、`render_frame` が新しい公開の問い合わせ `DrmSurface::vrr_change_pending()`(規則は私的な関数 `vrr_change_pending(current, pending, prepared) = prepared && pending.vrr != current.vrr`。legacy の DRM はいつも偽)から設定する。`is_empty()` は `!crtc_change && Partial && 全部の面が skip`。`crtc_change` の間は `SKIP_CURSOR_ONLY_UPDATES` もカーソルだけの更新を間引かない。フレームは前の面のままの page flip で、`commit_pending` は偽のまま(ALLOW_MODESET の道に入らない)。`kokewm.patch` の patch 13 の 4 つのファイルの節を upstream 8a27023 との `diff -u` で作り直した(直す前の木から作り直すと前の節とバイトごとに同じになることを先に確かめた)。kokeWM の `FakeScanout::draw_frame` の「ダメージなし」の腕も、用意した値があれば画面のフレームを出し直す。試験: Smithay の `vrr_without_modeset` に 2 本(`a_prepared_value_is_a_change_to_carry_until_a_flip_settles_it`、`neither_a_refused_nor_a_busy_try_is_a_change_to_carry`)、L2 `output::vrr::tests::a_value_rides_on_a_page_flip_of_its_own_when_nothing_else_changed`(落ち着いた lit の偽物で、入と切の VRR だけのフレームが modeset なしに運ばれ、次の変化のない描き直しはまた空)。赤は `target/m5a/cpp-fix/red/P1-1-kokewm/`、`P1-1-smithay/`、`P1-1-red-tree.diff`。`DrmCompositor` の配線(`render_frame` が問い合わせを読む 3 行)は KMS と GBM なしで組めないので、読んで照らした。
- **P2-1、P2-2**(作業者 P2。作業木 `target/wt-m5a-cpp-fix-P2`。判断 29.3 の J-1530–J-1537、J-1445 を改めた): ホストの commit とフレームの組を `core/app/nested/host_commits.rs` の `HostCommitFrames` に出した(`committed(commit, frame)` は上限 `CAP` = 64 で忘れた最古のフレームを返し、`told(commit)` はちょうど同じ組だけを取る)。`Presentation::take_one` と `State::frame_shown_one`、`frame_discarded_one` を足し、ネストのホストが presentation を言うときだけ使う(TTY、headless、言わないホストは `take_through` のまま)。上限で忘れたフレームはその場で `frame_discarded_one`。試験: L0 3 本(順の外の B、A、C。知らない commit と 2 度の told。上限)、L2 2 本(順の外の discarded と shown)、ネストの GPU の試験 `a_newer_commit_discarded_first_leaves_the_older_frames_feedback`(偽のホストの台本 `HostScript::DiscardNewestFeedback`)。試験の helper `draw_a_commit` はホストが送ったフレームを読むまで待つ。赤は `target/m5a/cpp-fix/red/P2-1/`(`unit-and-l2.log` の 4 本と `nested-gpu.log`)。
- **P3-2**(作業者 CP。作業木 `target/wt-m5a-cpp-fix-CP`。判断 29.4 の J-1538–J-1545): V2 の入口 `DrmPresenter::try_vrr(on)`(`ScanoutChain + VrrSwitch` の chain)を足した。新しい `VrrSwitch::next_vrr()`(次の commit かフリップが書く値。KMS は Smithay の `DrmCompositor::vrr_enabled()`、偽物は `FakeVrr::next()`)を試しの前に読み、値を変える `Prepared` なら `composite_next()` で次の present に全面の合成のフレームを queue させる。呼び手(V2)は `Prepared` でその出力のフレームを求める。費用は切り替えごとに全面の合成と、ほかの回りのバッファの全面の追いつき(偽物で 2 回)。製品からはまだ呼ばれない。試験: L2 `core/output/drm/tests/vrr.rs` の 3 本(温まったダメージのない出力で入と切が次の present に運ばれる。何も変えない試し、断り、繰り返しは何も queue しない。フリップを待つ間の試しはそのフリップの後に運ばれる)と、`output::vrr::tests` の `next_vrr` の試験。赤は `target/m5a/cpp-fix/red/P3-2/`(chain に渡すだけの stub で 3 本とも `Skipped`)。
- **K0-10**(git の外の木 `target/m5a/kms-probe/`。判断 29.1 の J-1512–J-1519、J-1356 を改めた): 新しい `kms::crtc_mode(mode_id, read)` が CRTC の MODE_ID を mode に引き(0 は mode なし、読めないか解けない blob は誤り)、本物の装置と偽物の両方が使う。`restore_plan` は起動中で mode のない CRTC を断る。戻しの要求は組んだ直後(read の段)に TEST+ALLOW_MODESET で確かめ(`report.restore.pre_test`)、断られたら何も変えずに止める。本物の commit を 1 度も送らずに終わったら、終わりの戻しは送らない(`skipped: stopped before any change`)。単体の試験は 50 本から 56 本(新しい 5 本は直す前に落ちた)。赤は `target/m5a/k0fix/red/K0-10/`。S9a の探り `target/m5a/s9a/bin/kms-probe` を同じ形で作り直し、sha256 は `6340551880f11a03ee105607683a55abb9c789ec2b63eb9af59d53286b4e7809`(前の物は `target/m5a/k0fix/`)。手順書(`target/m5a/s9a/procedure.md`)の「seat、read」の行、5 の終わりのコード `4`、抜け方、こちらの準備に、灰になる前に止まる新しい終わり方を足した。ユーザーが打つものと終了コードは変わらない。本物の装置では何も回していない(`--dry-run` と単体の試験だけ)。

**P1-1 と P3-2 の重なり**(統合。J-1565): 2 つは同じ穴の直しで、両方を入れた。P1-1 の後は、方針が `Prepared` で求めたフレームはダメージがなくても空にならず、前の面のままの page flip が GPU の仕事なしに値を運ぶので、`DrmPresenter::try_vrr` の全面の合成は値を運ぶには要らない保険になる(CP の作業者が予備とした「今の面を GPU の仕事なしに出し直す」形は、P1-1 の `crtc_change` が patch 13 の中で与えた)。外すかは V2 が S9-2 の測りで決める。統合で重なったのは doc のコメント(`kms.rs`、`vrr/tests.rs`、`fake_scanout.rs` の頭書き)と文書だけで、振る舞いのコードは重ならなかった。両方の試験が一緒に通ることを統合の門で確かめた。

## 5. 統合と門

当てた順は P1、P2、CP、FLK(どれも 99ef3bd の上の patch を `git apply --3way`。K0 の直しの文書は先に主の作業木にあった)。判断の番号は judgment-log 29 章に割り直した(J-1562)。衝突は P1 と CP の VRR の文書と doc のコメントだけで、両方の文を合わせた(J-1563)。CP-M5a-P と一緒に、M5a の波 1 の作業者 FLK(試験の仕組みの直しと CP-M4-R1 の minor 7 件。`docs/design/cp-m4-r1-review.md` の 7 章)と、S8 のビルドの e2e の 2 回目の記録(m4-plan の 2026-10-15 の追記)を同じコミットに入れた。

門(主の作業木、`target/m5a/wave1/integ1/`): `check.sh` は全部の段が通った(試験 4083、失敗 0、無視 15。作業木では道の長さで落ちた `app::portal` の logind の 2 本と e2e の `u4_session_script` の 1 本も通った。Smithay の写しの試験 12 本を含む)。`check-cs.sh` は通った(C# 379)。`check-gpu.sh --tier full --no-fail-fast` は GPU の試験 3530 が全部通り(無視 22)、e2e は 485 が全部通り(`private_services` の 4 本、PipeWire の link の fixture を含む。前の統合で時々落ちたもの)、重い e2e 10 本が全部通った。指紋は前後で変わらない。 作業木で回らなかった 5 本(portal の logind の 2 本、e2e の `u4_session_script`、`private_services` の 2 本)はどれもこの門で通った。

## 6. 後に回したものと開いた項

- **P1-2**(minor): `page_flip` と `commit` の組み立ての失敗が値を戻さない。patch 13 の中の直しで、ADR-002 決定 4 のユーザーの承認(patch 9–13 をまとめて聞く)の前に直すのが筋。V2 の前。
- **P3-1**(minor、V2): ADR-028 の追記「CP-M5a-P」の 3 と J-1507 の文を改め、V2 の L2 にカーソルだけのフレームと VRR の切り替えの組みと、組み合わせだけを断る偽のデバイスの試験を足す。続けて断られたら `try_vrr` を休む。
- **P3-3**(minor、X1): `docs/research/evidence/m5a-p/P3.md` の 2 の 5 と 6 を改め、X1 の L2 で最初の draw の失敗の後の BO の違いを確かめ、最初のフレームの BO の照らしを WARN にする。
  - 注(2026-10-15、M5a の波 3 の X1): 直した(`Handed::check_first_frame` の WARN、P3.md 2 の 5 と 6 の注、L2 `a_failed_first_draw_leaves_the_first_frame_on_another_buffer_and_warns`、Smithay の README の上げ方の 7。J-1975)。
- **P3-4**(minor、V2): `vrr.rs` の `VrrTry::Prepared` の doc の inactive の場合を正確にし、用意 → inactive → queue の断り → resume → フレームの試験を足す。
- **V2 へ**: 試しはどれも `DrmPresenter::try_vrr` を通し、`Prepared` でその出力のフレームを求め、`render_frame` の前に試す。失敗した queue、resume、DPMS の消しで戻った値はまた試す。J-1483(`try_vrr` を `ScanoutChain` に寄せるか)を決める。P1-1 の後の `DrmPresenter::try_vrr` の全面の合成を外すかを S9-2 の測りで決める(J-1565)。
- **D1 へ**: `FakeScanout` に `SKIP_CURSOR_ONLY_UPDATES` を写す(J-1525)。`KmsScanout` の合成の強い(`composite_next` の後)は直接スキャンアウトを本当に切る(CP の見直し)。(2026-10-15、波 1 の統合: D1 の `PlaneFlags::COMPOSITE` で満たした。`SKIP_CURSOR_ONLY_UPDATES` の写しは D3 か C1 に残る。J-1674)
- **K0 の残り**(minor 11 件): S9a の前に手軽な 4 件(K0-12: 手順書の SysRq の確かめと、0/3 で戻せたときだけ次へ。K0-3: `RunPidFile` と kill の前の `/proc/$p/exe`。K0-1: 外側の `timeout`。K0-7: 起床の事象を全部見る `settle()`)を直すのがよい。ほかは記録だけか S9a の後。(2026-10-15、K0 の minor の直し。git の外の木。判断の記録 31.1 の J-1680–J-1697: 4 件と、手軽な K0-2(要約の `RESTORE FAILED` の行)、K0-9(enable の後の絵の戻しを装置が断ったら restore へ)、K0-11(戻しの後の読み戻しで合格を決め、held を戻しの blob に限る)を試験を先に直した。S9a の探りと手順書を置き換えた(sha256 と変わった所は `target/m5a/k0fix/k0-minors.md`)。残りは K0-4、K0-5、K0-6、K0-8 で、S9a の結果で要ると分かったら直す)
- **実機**: P1-1 の `DrmCompositor` の配線と P3-2 の全面の合成の費用は、K0(S9a)と S9-1、S9-2 で見る。
- **patch 13 のユーザーの承認**(ADR-002 決定 4): P1-1 で中身が増えた。patch 9–12 と一緒に聞く。
- **Codex の見直し**: この直しの差分(P1、P2、CP、K0 の直しと FLK)は Codex に見せていない(作業と統合の指示が Codex とほかのモデルを禁じる)。CP-M5a-1 の見直しに含める。
