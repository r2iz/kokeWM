# CP-M3-1a の Codex の見直し(記録)

- ステータス: 記録(2026-10-10、直しの波の統合の時点。前の版は git の外の仕分けの時点の草案 `target/codex-review/cp-m3-1a/record.md`)。束 D1–D4 の見直し、仕分け、直しの波(D1、D2、D3D4 の 3 つの束)、統合(M3 の波 3 の前半と一緒に、5cf31a4 の上)と門まで。R(直しを Codex に見せる回)とユーザーの決定(6 章)はこれから。
- 範囲: ブランチ `m3` の 6ab8dbd..7050950。a6d4972(CP-M3-0 の閉じの波と Z14 の取り直し)、979cf22(M4 の計画。文書だけ)、7050950(M3 の波 2: C0、T1、C1、R2、K2、P1 のサンプル、R2b、R4b)。CP-M3-0 の記録(`docs/design/m3-codex-review.md`)の 10 章が「次の `main` へのマージの前に Codex に見せる」とした閉じの波は、この範囲に入る。5cf31a4(M5a と M5b の計画。文書だけ)は 7050950 の後なので範囲の外。
- `main` は 6ab8dbd のまま。次の `main` へのマージの前に、この直しと M3 の波 3 の前半(P2、P3、H4、Z7b、R1、Z5b、R5)を含む `m3` の差分を Codex の見直し(M3 の見直し)に出す(7 章)。
- 元の記録(どれも git の外。ここには要点と ID だけを書き、Codex の答えそのものは写さない): Codex の答え `target/codex-review/cp-m3-1a/D<n>.md`、その仕分け(`results.json`)、直しの作業者と見直しの報告と赤の記録(`target/m3/cp1a-fix/`)。
- 略: `core/` = `crates/kokewm-core/src/`。**束**(D1–D4)は Codex の 1 回の実行に出す範囲。判定と重さの言葉は M2 の記録(`docs/design/m2-codex-review.md` の 4 章)と同じ。

## 0. 要約

- **回した**: D1–D4 の 4 つの束。4 つとも終了コード 0 で、1 回で完了した。回し直しはない。Codex は読むだけで、ビルドも試験も GPU も使っていない。
- **指摘**: Codex は 18 件(critical 3、major 10、minor 5)。仕分けの後は critical 0、major 5、minor 12、取り下げ 1。判定は、確か 17、推測のまま 0、取り下げ 1(D4-05)、重複 0。
- **確かな major**(5 件): D1-1(viewport の source だけが変わったカーソルが描き直されない)、D2-1(cursor session と子の capture session の強い参照の循環)、D2-2(源が消えた後の capture に failed が届かない)、D2-3(2 つ目のボタンが drag の serial を消す)、D3-04(低い Hz の headless が Lost で終わる)。**5 件とも直した**(4 章)。
- **直した minor**: D1-2、D1-3、D2-4(文書)、D3-01、D3-02(文書)、D4-01、D4-02(写しの一致)、D4-03、D4-04、D4-06、D4-07。仕分けで後に回すとした D3-01 と D4-07 も、安かったので D3D4 の束で直した。
- **後に回したもの**(5 章): D3-02 の本当の直し、D3-03(C2)、D4-02 の錠(H5)、D4-05(取り下げ。任意)。(2026-10-10、M3 の波 3 の後半)D3-03 は C2 で、D4-02 の錠は H5 で直した(5 章)。
- **ユーザーの決定が要るもの**(6 章): Smithay の patch 9(波 2)と、D2-1 と D2-2 を直した patch 10 と 11(ADR-002 の決定 4)。同じ統合に入った波 3 の前半の R5 の `VIRTUAL_KEYBOARD` を `ORDINARY` に(J-339)。
- **統合と門**(7 章): 6 つの差分(波 3 の前半の 3 つと直しの 3 つ)を 5cf31a4 の上に当て、R2 の headless に Z5b の `Shown` を渡す直しを赤から足した。

## 1. 束の記録

時刻と Codex の session id は仕分けの記録にないので書かない。重さは critical / major / minor。

| 束 | 中身 | モデル | tokens | Codex の重さ | 仕分けの後 | 判定(確か / 推測 / 取り下げ / 重複) |
|---|---|---|---|---|---|---|
| D1 | カーソルのタイルと描画(`core/elements/cursor.rs`、`crates/koke-render` の plan、`crates/koke-resource` の census) | gpt-6.1-sol、medium | 128,638 | 0 / 1 / 2 | 0 / 1 / 2 | 3 / 0 / 0 / 0 |
| D2 | capture と DnD と toplevel の一覧(Smithay の image-copy-capture と patch 9、`core/app/capture.rs`、`core/app/dnd.rs`、`core/app/toplevel_list.rs`) | 記録なし | 145,141 | 1 / 2 / 1 | 0 / 3 / 1 | 4 / 0 / 0 / 0 |
| D3 | headless のバックエンド(`core/backend/headless.rs`、`core/app/headless.rs`、`core/output/headless.rs`、CLI、e2e の後片付け) | gpt-6.1-sol | 142,345 | 1 / 3 / 0 | 0 / 1 / 3 | 4 / 0 / 0 / 0 |
| D4 | skel と stage とスクリプトと試験(`core/defaults`、`data/skel/policy`、`scripts`、e2e) | gpt-6.1-sol、medium、fast | 110,236 | 1 / 4 / 2 | 0 / 0 / 6、取り下げ 1 | 6 / 0 / 1 / 0 |
| 計 | — | — | 526,360 | 3 / 10 / 5 | 0 / 5 / 12、取り下げ 1 | 17 / 0 / 1 / 0 |

- 仕分けはどれも読むだけ(`git show 7050950:<path>`)で、ビルドも試験も回していない。
- D2 の仕分けでは、Smithay の upstream(cf43a02)、wayland-server 0.31.14、wayland-scanner 0.31.11、プロトコルの XML、ADR-002、ADR-010、judgment-log と照らした。D1 の仕分けでは、vendored Smithay の `RendererSurfaceState::update_buffer` と damage tracker と照らした。
- D4 の標準エラーにあった誤りは、関係のない binary_ninja の MCP の接続のものだけ。
- 仕分けの後の minor の数は取り下げを除く。

## 2. 仕分けの規則

CP-M3-0 の記録(`docs/design/m3-codex-review.md`)の 2 章と同じ。確かな critical / major は次の CP の前に直す。確かな minor は、小さければ(1 ファイルの中、半日未満)直しの波で直し、そうでなければ記録して回す。ADR の決定やユーザーの決定に触れるものは、直さずにユーザーに聞く。

- 重複: なし。近いが別のもの:
  - D1-3 は、CP-M3-0 の閉じの波の C1-05 の `Tracked::move_to` に残った端。同じ記録の 5.5 の「加算が先なので overflow の panic では何も変わらない」は、別の key のときだけ正しい。
  - D3-01 は R2-01 と同じ種類(PID の使い回し)だが、別のコード(e2e の `sway.rs` の後片付け。6ab8dbd の前からある)。
  - D2-1 と D2-2 は同じ Smithay のファイルに当たるので、同じ作業者に渡す。D2-1 には、仕分けで見つけた穴(親のいない子の `active_frame` を `FrameData::destroyed` が外さない)を含める。
  - D3-02 と D3-04 は、どちらも ADR-013 の決定 4 の文に当たる。
  - D4-02 のロックは H5 と組む(H5 が起動のときに `policy/` を写すと、並んだ 2 つの起動が互いの manifest の更新を失いうる)。

## 3. 各束の仕分けの表

重さは「Codex → 仕分けの後」。状態の列は、仕分けの時点の扱い(直しの波、統合で直す、後に回す、記録だけ、ユーザーの決定)を、直しの波と統合の後の結果に書き換えた(2026-10-10)。判断の番号は `docs/design/judgment-log.md` の 13 章。

### 3.1 D1(カーソルのタイルと描画)

| ID | 要点 | 重さ | 判定 | 扱い | 状態 |
|---|---|---|---|---|---|
| D1-1 | `CursorIdentity` の `PieceState` は (id, commit, 相対の場所) しか比べない。カーソルの部品の src だけが変わる変更(attach のない `wp_viewport.set_source`)は、集約した `CursorElement` の commit にも `src()` にも出ない。damage tracker は変化を見ず、静止画面では古いカーソルが残る | major → major | 確か | Smithay の `update_buffer` は新しいバッファのときだけ damage を足す。`CursorElement::src` は大きさしか返さない。damage tracker は `instance_matches` と `damage_since` で判断する。wp_viewporter は広告済みなので、どのクライアントからも起こせる。赤: `app/cursor/tests.rs` の `a_new_viewport_source_of_the_cursor_surface_redraws_it`(attach の後に source だけを変えて commit し、同じ `OverlayCache` で `output_elements` を作り直し、カーソルの commit が進むことを見る。testkit の `client/cursor.rs` に、attach なしで viewport を commit する helper)。直し: `PieceState` に `src`、`transform`、`alpha` を足し、`p.src()`、`p.transform()`、`p.alpha()` で埋める。doc と J-179 も直す | **直した**(D1 の束。`PieceState` は (id、commit、場所、src、transform、alpha) を比べる。赤: `elements::overlay::tests::a_cursor_surface_showing_another_part_of_its_buffer_is_drawn_again`。J-179 を改め、J-351–J-355) |
| D1-2 | `Ndc::rect` が i32 のまま原点を引く。原点が正のタイルで `dst` が `i32::MIN` に近い op はオーバーフローし、debug では panic する。描かない Solid でも damage を見る前に起きる | minor → minor | 確か | 公開の `FrameRecorder::draw_cursor` は任意の op を受ける。ただし kokeWM の adapter の region は、部品の合併を出力に切り取ったもの。原点が 0 か、どの部品も原点より左上に出ないので、届く道はない。赤: 原点が正(left 30)で `dst.left() = i32::MIN`、damage が空の Solid の plan の試験(panic しない、copy のほかに draw がない)。直し: f64 で引く。`Ndc::local` は変えない | **直した**(D1 の束。f64 で引く。赤: `plan::tests::a_cursor_operation_far_off_the_tile_draws_nothing`。J-356、J-357) |
| D1-3 | 同じ key への `Tracked::move_to` は先に加算するので、`u64::MAX` の近くでは台帳が変わらないはずなのに panic する。doc の panic の条件はこの場合を言っていない | minor → minor | 確か | 同じ key なら同じ `Arc<Counter>` に `plus_one` してから `minus_one` する。呼び手は `koke-gpu/src/memory.rs` の `count_as` だけで、実際には届かない。赤: `track_bytes(key, u64::MAX)` の後の `move_to(key)` が panic せず、snapshot が変わらず、drop の後に空になる。直し: key が同じなら早く戻る | **直した**(D1 の束。同じ key は早く戻る。赤: `crates/koke-resource/tests/census.rs` の `moving_to_the_same_kind_changes_nothing`。J-358) |

### 3.2 D2(capture と DnD と toplevel の一覧)

| ID | 要点 | 重さ | 判定 | 扱い | 状態 |
|---|---|---|---|---|---|
| D2-1 | cursor session の `CursorSessionInner.session_obj` と子の capture session の resource が、強い参照で循環する。両方を壊しても、client が切れても、メモリが戻らない。親を先に壊すと、`active_frame`(damage の Vec、`WlBuffer`、その shm pool)も残る | critical → major | 確か(循環は upstream の cf43a02 にあり、patch 9 が持ち込んだものではない) | scanner の resource は data を `Arc` で持ち、`DataInit::init` がそこに Arc を入れる。普通の screencast(cursor の metadata)で毎回漏れる。ただし、生きた frame への damage だけでもメモリは増やせるので、この漏れで新しく落とせるようになるわけではない。だから major。赤: `new_cursor_session` で census の `Tracked` を `session.user_data()` に置き、子 → 親、親 → 子、client の切断、親を先に壊して frame と damage を残す、のどれでも `capture.sessions` が基準に戻ることを見る。直し: `capture_session_created: bool` と `session_obj: Option<Weak<…>>`(stopped、`update_constraints`、Drop は upgrade で送る)。`FrameData::destroyed` は親のいない子の `active_frame` も外す。`third_party/smithay/kokewm.patch`、README、ADR-002 の追記 | **直した**(D2 の束。Smithay の patch 10。**ユーザーの承認待ち**。J-361–J-363、J-365) |
| D2-2 | `create_frame` の後、capture の前に源が消えると、その frame は capture を送っても failed を受け取らない | major → major | 確か | Session と CursorSession の Drop は `active_frame` を取ってから `fail(Stopped)` を呼ぶが、`capture_requested` が false なので記録するだけ。後の `Capture` は `capture_requested \|\| failed.is_some()` で黙って戻る。プロトコルの「failed を送らねばならない」と、ADR-010(34 行、286 行)の約束に反する。赤: `capture/tests.rs` に `a_frame_captured_after_its_source_went_fails_as_stopped`(toplevel の session で create_frame、unmap、attach_buffer と capture で、failed(stopped) がちょうど 1 回)と、cursor session の同じ試験(testkit の `client/capture.rs` に failed の理由の記録)。直し: `Capture` で `capture_requested` を立てた後、記録した failed を送る。止まった session の上の frame は最初から failed=Stopped | **直した**(D2 の束。Smithay の patch 11。**ユーザーの承認待ち**。J-361、J-364) |
| D2-3 | 2 つ目のボタンの押下が `UserSerials` の `button_press` を上書きする。まだ有効な implicit grab の serial での `start_drag` が取り消される | major → major | 確か | Smithay の ClickGrab の serial は最初の押下 A のままで、全部のボタンが離れるまで続く。kokeWM の台帳は種類ごとに最新の 1 つしか持たない。J-252 の前提「serial はいつも押した者の最新の押下」が崩れる。偽の serial と他の client の serial は、`has_grab` と origin の検査がすでに断る。赤: `dnd/tests.rs` の `a_drag_on_the_first_press_survives_a_second_button`(左 A、右 B、`start_drag(A)` で drag が始まる)。他の client の試験と、押した者の別の窓の試験は緑のまま。直し: `dnd.rs` の `got_user_action` の検査を外す。モジュールの doc、J-252 を置き換える判断、ADR-017 の R4b の追記。popup の grab の検査(`popups.rs:188`)はそのまま | **直した**(D2 の束。`got_user_action` の確かめを外した。J-252 を J-366 で置き換え) |
| D2-4 | 起動の世代(CLOCK_MONOTONIC の ns の下 32 ビット)は、起動ごとに違うとは限らない。ADR-010 と J-190 の「前の起動の識別子は今の窓に当たらない」は言い過ぎ | minor → minor | 確か | 約 4.29 秒で一周するので、確率 2^-32 で重なる。1 回の起動の中の一意性(プロトコルが求めるもの)は満たしている。(a) 文書を確率の話に直す、(b) rustix の getrandom で 64 ビットの nonce にし、32 文字の識別子にする | **直した**(D2 の束で文書だけ。(a)。J-190 を J-367 で改めた) |

### 3.3 D3(headless のバックエンド)

| ID | 要点 | 重さ | 判定 | 扱い | 状態 |
|---|---|---|---|---|---|
| D3-01 | e2e の後片付け `kill_session_processes()` は、`/proc/<pid>/environ` で sandbox の所属を確かめてから、PID の番号で SIGKILL を送る。その間に PID が使い回されると、同じユーザーの別のプロセスを殺しうる | critical → minor | 確か | 窓は同じ closure の中の数 µs で、`pid_max`(4194304)を一周しないと起きない。試験だけのコードで、6ab8dbd の `HeadlessSway::drop` の前からある(D3 は呼び手を 1 つ足しただけ)。本番の reaper は pidfd を使う。直すなら `pidfd_open` → environ → 所属 → `pidfd_send_signal`。ESRCH は終了済みとし、pidfd が開けなければ番号に戻さず報告する | **直した**(D3D4 の束で早めた。pidfd でだけ信号。J-376) |
| D3-02 | vblank の look が遅れたとき、予約した vblank の後(look の前)に GPU が終えたフレームも、予約した vblank の時刻で presented にする | major → minor | 確か | ADR-006 の R2 の追記(186 行)と ADR-013(213 行)が明示して選んだ規則。ずれはループの起床の遅れまでで、見せる中身は正しい。Codex の `ready_at` の案は採らない(完了は look でしか観測しないので、毎フレーム vblank を 1 つ逃し、半分の速さになる)。本当に直すには GPU の絶対の完了時刻が要る(calibrated timestamps か、vblank の直前の確認) | **文書を直した**(D3D4 の束。ADR-013 の追記 CP-M3-1a の 2。本当の直しは 5 章。J-374) |
| D3-03 | デバイスロストからの作り直しの後も、headless の presenter の pending と `SyntheticVblanks` の予約が残る。新しい timeline は前の `last_submitted` から始まるので、キャンセルされたフレームが次の vblank でフリップし、shown と presented になる | major → minor | 確か | ロストの経路だけで、1 refresh の間に限る。KMS も IN_FENCE の通知された queue 済みのバッファを出すので同じ。ADR-021 の「presenter は保留のフリップごと残す」に従っている。見張りは新しいデバイスのフリップを見るので騙されない。C2 で `shown()` を読むようになると問題になりうる | **後に回した**(C2 で。J-375。5 章)。**C2 で直した**(2026-10-10、M3 の波 3 の後半。J-475) |
| D3-04 | `--outputs WxH@HZ` は 0 Hz より上ならどれも受ける。フリップの上限(late 1 秒、lost 12 秒)は submit から数えるので、0.083 Hz 未満では GPU が終えたフレームも Lost になり、終了コード 4 で終わる。1 Hz 未満では毎フレーム late の警告が出る。回復の見張りの最初のフリップの 10 秒も同じ | major → major | 確か | `watch_flip` は submit の時刻から数え、予約した vblank は最大 1 refresh 先。pacing のタイマが先に Lost を出し、`Stop::PresentFailed` になる。0 より上の値は ADR-013(210 行)と J-206 で有効とされている。赤: cli の `headless_outputs` の試験で `@0.999` と `@0.05` を断り `@1` を受ける。ManualClock の L0 で、下限の Hz で vblank ちょうどに queue したフレームが Late も Lost も出さない。直し: `MIN_HEADLESS_REFRESH_MHZ = 1_000`(境目で Late と競合するなら 2 Hz)。usage、ADR-013 の決定 4、`docs/architecture.md`、J-206 を改める判断 | **直した**(D3D4 の束。下限は 2 Hz: 1 Hz では境で Late と vblank が同じ時刻だった。J-372、J-373。J-206 を改めた) |

### 3.4 D4(skel と stage とスクリプトと試験)

| ID | 要点 | 重さ | 判定 | 扱い | 状態 |
|---|---|---|---|---|---|
| D4-01 | `Manifest::save` は一時名 `.manifest.toml.<PID>` を create+truncate で開く。hardlink の先を書き潰し、FIFO なら開くところで止まる。失敗のときは、自分の作っていない名前も unlink する | critical → minor | 確か | `<state>/defaults` はユーザー自身のディレクトリ(J-238)なので、同じユーザーにしか置けず、権限の境は越えない。`copy::hidden_dir` の作り方(新しく作る)とそろっていない。赤: 一時名に FIFO と hardlink を置き、`copy_in` が止まらず、先のファイルが変わらない。直し: `create_new`、0o600、NOFOLLOW、`-<n>` で名前を変えて試す。消すのは自分で作ったものだけ | **直した**(D3D4 の束。`.manifest.toml.<pid>-<n>` を create_new、0600、no-follow で。J-377) |
| D4-02 | pristine が、置いた写しや manifest とずれうる。並んだ 2 つの kokeWM の負けた側が勝った側の pristine を置き換える。src を 2 度読むので、その間に skel が更新されると版が混ざる | major → minor | 確か | pristine を使うのは M4 の後の三方比較から(m3-plan 3 の 36、11 章)。違う skel の同時の起動か、起動中の数 µs の更新が要る。赤: `copy_in` の後、pristine の各ファイルの sha256 が manifest の files と等しい。直し: pristine は `Staged` の写し(`tmp/name`)から作る | **写しの一致を直した**(D3D4 の束。pristine は置く写しから。J-378)。錠は H5(5 章)。**錠も H5 で直した**(2026-10-10、M3 の波 3 の後半。J-455) |
| D4-03 | s7-hang の subshell は、`process_start` の失敗や `hang-tool.pid` の書き込みの失敗でも道具を exec する(errexit がない) | major → minor | 確か | 自分の `/proc` が読めないか、作ったばかりの run ディレクトリに書けないときだけ。`timeout` と `end_helper` では止まり、失うのは pidfd の予備の道だけ。赤: `tty_run_script/s7.rs` で、`hang-tool.pid` をディレクトリにした偽の道具(calls がない、`hang-tool-exit` が 0 でない)。直し: `start=$(process_start "$me") \|\| exit 1`、数字か確かめる、`printf … >pid \|\| exit 1` の後で exec | **直した**(D3D4 の束。記録できなければ subshell は exit 1。J-379) |
| D4-04 | IDE の csproj は DEBUG、TRACE、NET* を定義し、ホストの `CSharpParseOptions` は何も定義しない。`#if` の枝が違う | major → minor | 確か | csproj の注釈と J-234 は「同じ言語の設定」と言う。csproj は補完のためだけで、ホストのコンパイルが正。ずれは診断で見える。赤: `check-cs.sh` の段 7 で、写した skel に `#if DEBUG \|\| TRACE \|\| NET …` / `#error` の probe を置いて `-warnaserror` でビルドする。直し: Sdk.props の後に `DisableImplicitFrameworkDefines=true` と空の `DefineConstants` | **直した**(D3D4 の束。暗黙の記号を 3 つとも切った。J-380) |
| D4-05 | headless のペーシングの e2e が、実時間の待ちを外しても緑のまま | major → — | 取り下げ | 待ちは `SyntheticVblanks::look` が `now < vblank.at` で None を返すことで守られる(L0 の `a_look_before_the_vblank_changes_nothing`)。look が `now` を見なくなれば、同じ refresh の中で seq が重なり、`seq1 > seq0` で落ちる | 記録だけ(取り下げ) |
| D4-06 | 相対の `XDG_CACHE_HOME` で、IDE の bin/obj が設定のディレクトリの中に出る | minor → minor | 確か | 空でなければ何でも採る。Rust の `Dirs::resolve` は相対を無視する。赤: `check-cs.sh` に `XDG_CACHE_HOME=cache` の回(skel の policy の下に `cache/` ができない)。直し: `/` で始まるときだけ採り、ほかは `$(HOME)/.cache` | **直した**(D3D4 の束。絶対パスの `XDG_CACHE_HOME` だけ。J-380) |
| D4-07 | `check-spdx.sh` は、先頭 5 行の中の複数行の文字列にあるタグの行を通す | minor → minor | 確か | 行ごとの正規表現で、文字列の中か外かを知らない。REUSE より厳しく、すり抜けにはわざとの形が要る。直すなら負の例(Rust の raw string、Python の三重引用)と、先頭のコメントの塊だけを見る形(`#!`、`#`、`/* */`、`<!-- -->` を壊さない) | **直した**(D3D4 の束で早めた。コメントの形はファイルの種類ごと。見直しでブロックのコメントの後のコードも断った。J-381) |

## 4. 直しの波

仕分けの組み方(単位 A、B、C を 7050950 から)は、統合の都合で次のように替えた。作業者の決まりは CP-M3-0 の記録の 5 章のまま(worktree ごとに `CARGO_TARGET_DIR` を分ける、`flock target/locks/build.lock scripts/capped.sh` で回す、`/tmp` に書かない、試験を先に書いて赤を見る、作業者はコミットしない、作業者ごとに別の見直しの役が差分、赤の記録、門のログを読む)。

- **基**: 5cf31a4(M5a と M5b の計画の後の `m3`)。worktree は `target/wt-cp1a-{D1,D2,D3D4}`。
- **束**: 束ごとに 1 人の作業者と 1 人の軽い見直し。赤の記録は git の外の `target/m3/cp1a-fix/red/<ID>/`(仕分けの `target/m3-1a/cp/red/` ではない)。差分は `target/m3/cp1a-fix/{D1,D2,D3D4}.patch`。
- **判断の番号**: 作業者は仮に J-302 から振り、統合が 13 章で振り直した(J-387)。

| 束 | 指摘 | 結果 | 赤の試験 | 見直し |
|---|---|---|---|---|
| D1 | D1-1、D1-2、D1-3 | 3 つとも直した。testkit に `ClientSurface::Cursor` と `TestClient::commit_cursor_surface`。J-179 をその場で改め(ADR-010 の追記の 3、architecture.md も)、変更の記録に足した | `elements::overlay::tests::a_cursor_surface_showing_another_part_of_its_buffer_is_drawn_again`(直す前は最後の「描き直す」だけが落ちた)、`plan::tests::a_cursor_operation_far_off_the_tile_draws_nothing`(直す前は overflow の panic)、`moving_to_the_same_kind_changes_nothing`(直す前は census bytes overflow) | 通過。直しなし。NaN の alpha は今の部品では起きない(J-360) |
| D2 | D2-1、D2-2、D2-3、D2-4 | Smithay の patch 10(`CursorSessionInner.session_obj` を `Weak` に、frame が作った session を弱く持ち、壊れたらそこから外す。仕分けで見つけた孤児の frame の穴も閉じた)と 11(`capture` は記録した失敗を 1 回送る。止まった session の上の frame ははじめから `stopped`)。`capture.sessions` の census を Smithay のセッションの `user_data` に。`dnd_requested` の `got_user_action` の確かめを外した。D2-4 は文書(a)。`kokewm.patch` は 11 になり、cf43a02 の写しに当てると vendored の木と同じ | `app::capture::tests` の 7 つ(cursor session が親より先か後に、クライアントと一緒に、frame を持って去っても数えが戻る、去った cursor session の capture session が新しい frame を作れる、窓と出力が消えた後の capture が `stopped`)。既存の `sessions_are_counted_until_they_or_their_clients_go` も census を移すと赤。`app::dnd::tests::a_drag_on_the_first_press_survives_a_second_button` | 通過。直しなし。似た穴の候補: `popups.rs` の `xdg_popup.grab` は今も最新の押下を求める(5 章) |
| D3D4 | D3-01、D3-02、D3-03、D3-04、D4-01、D4-02、D4-03、D4-04、D4-06、D4-07 | D3-04(下限 2 Hz。`app::headless::MIN_REFRESH_MHZ`)、D3-01(pidfd)、D4-01、D4-02(写し)、D4-03、D4-04、D4-06、D4-07 を直した。D3-02 は文書。D3-03 は後に回した。ADR-013 に追記「CP-M3-1a の直し」 | cli の `@0.05`、`@0.999`、`@1`、`@1.999`、`@1000.001` を断り `@2`、`@1000` を受ける。L0 の `a_finished_frame_at_the_slowest_refresh_flips_before_it_is_late`(1 Hz では Late が vblank と同じ 104 s)。`session_members_are_signalled_through_their_pidfds`(コンパイルの赤)。一時名の hardlink と FIFO。pristine と原本の食い違い。`the_hang_driver_runs_no_tool_it_cannot_record`。`check-cs.sh` の 7 の probe(CS1029)と `XDG_CACHE_HOME=cache` の評価。`spdx_tags.rs` の負の例 | 通過、直し 2 つ: ブロックのコメントの後にコードが続く行をコメントとしない(D4-07 の続き。赤 `red/D4-07-review/`)、後始末の `kill` は panic せず報告する(D3-01 の続き。`Drop` の中で回るため) |

- 統合の文書(仕分けが統合に回したもの): D2-4 の (a) は D2 の束が書いた。m3-plan の H5 の行に D4-02 の錠を書いた(D3D4 の束)。CP-M3-0 の記録の 5.5 の C1-05 の文に D1-3 の注を足した(統合)。

## 5. 後に回すもの

次の CP を止めないもの。M3 の項目は m3-plan に足さず、ここを正とする(D4-02 の錠だけは H5 の行に書いた)。

| ID | 重さ | 扱い | いつ |
|---|---|---|---|
| D3-02 の本当の直し | minor | GPU の絶対の完了時刻(calibrated timestamps か、vblank の直前の確認)。直すときは L0 で「vblank の後に完了し、look が遅いなら次の vblank」。`ready_at` を観測の時刻にする形は採らない(J-374) | 要れば M3 の後半 |
| D3-03 | minor | headless だけの `abandon_pending()` を `OffscreenPresenter` と `SyntheticVblanks` に。時計と feedback の破棄も一緒にし、`reset_buffer_ages` とは分ける。ADR-021 の「presenter は残す」の例外として書く。先に gpu_tests で赤(J-375) | C2(`shown()` を読む前)。Z5b は済んだ。**済み(2026-10-10、C2)**: 作り直しが通った後に `OffscreenPresenter::abandon_pending`、`SyntheticVblanks::abandon`、`State::frame_discarded`、`ClockEvent::FrameDone`(`reset_buffer_ages` とは別。赤は L3 の headless の試験。ADR-021 と ADR-013 の追記 M3 の C2。J-475) |
| D4-02 の錠 | minor | `<record>/.lock` の flock と、取った後の manifest の読み直し | H5(`policy/` を起動で写す前。m3-plan の H5 の行)。**済み(2026-10-10、H5)**: `defaults::Manifest::open` が `.lock` を `O_NOFOLLOW` で開いて flock し(10 ms ごとに 200 回まで。約 2 秒)、取ってから manifest を読む。`Manifest` を落とすまで持つ。赤は `defaults::tests::a_second_record_waits_for_the_first_and_reads_its_copy`(ADR-020 の追記 M3 の H5 の 5。J-455) |
| D4-05 | 取り下げ | 任意で、e2e に `Instant` の下限 | 任意 |
| D2-3 の隣(見直しの気づき) | — | `app/popups.rs` の `xdg_popup.grab` は今も台帳の最新のボタンの押下を求める。2 つ目のボタンを押している間に最初の押下で popup の grab を頼むと `popup_done`。まれ | 要れば仕分ける |
| activation の試験の時々の落ち(D2 の作業者の気づき) | — | `app::activation::tests::a_token_activates_until_its_deadline_only` は本物の時計で 30 秒の期限を 1 ms の余裕で見る。負荷の下で 1 回落ちた | 別の小さな直しで |

## 6. ユーザーに決めてほしいこと

1. **Smithay の patch 9、10、11**(ADR-002 の決定 4):
   - patch 9(波 2。cursor session の 2 度目の `get_capture_session` を `duplicate_session` に。J-202、J-259)。
   - patch 10(D2-1 の循環と孤児の frame)と 11(D2-2 の failed)。M6 まで進める goal の下の直しで採った(J-361)。仕分けの推奨は新しい patch(patch 9 を広げない)で、直しの単位で 2 つに分けた。どれも upstream の cf43a02 の欠陥で、公開の API を変えない。否なら ADR-002 の追記 CP-M3-1a の 6 のとおり外す。
   - 【推奨: 3 つとも承認する】
2. **`VIRTUAL_KEYBOARD` を `ClientCaps::ORDINARY` に**(M3 の波 3 の前半の R5。J-339。この見直しの範囲の外だが、同じ統合に入った): ADR-020 の決定 2 を変え、J-064(キャプチャの信頼の境は sandbox)を入力の注入に広げる。sandbox のクライアントは R4 で外す。【推奨: 承認する(s7-wtype が foot から動くために要る。wlroots と同じ)】
3. 次の `main` へのマージは、R(7 章)とこの記録のコミットの後、M3 の Codex の見直しを経て、あらためて聞く。

## 7. 統合と門(2026-10-10)

- **当てた順**: 5cf31a4 の上に `git apply --3way --binary` で、波 3 の前半の P2P3、H4Z7b、R1Z5bR5(どれも 979cf22 から)、直しの D1、D2、D3D4(5cf31a4 から)。ぶつかりは両方を残して合わせた: P2P3 は `Cargo.toml`、`Cargo.lock`、`core/app/mod.rs`、ADR-020、`docs/adr/README.md`(波 2 の K2、T1、C1 と)。H4Z7b は `core/app/runtime.rs`(P2 の import と)、ADR-020、ADR-023、architecture.md。R1Z5bR5 は `core/app/client/caps.rs`(C1 と T1 の `ORDINARY` と)、ADR-006、007、013、017、019、020 の追記の並び、architecture.md。D2 は architecture.md、D3D4 は ADR-023(K2 の追記の 3)、architecture.md、judgment-log.md(13 章を 1 つにした)。D1 はぶつからなかった。
- **統合の直し**(判断は J-383–J-387): R2(波 2)の headless は Z5b(979cf22 の上)の `render: Option<MonoTime>` に合わず、`Shown` も渡していなかった。`render_target` にし、合成の vblank の格子の時刻で `Shown` を `FrameDone` の前に渡した(赤: L3 の `app::headless::gpu_tests::the_frame_after_a_vblank_targets_the_next_vblank_of_the_grid`。目標が格子から 47,843 ns ずれた。git の外の `target/m3/cp1a-fix/red/INT-headless-shown/`)。headless は `SessionKind::Headless` を `start_services` に渡す。`ClientCaps::ORDINARY` は C1、T1 と R5 の両方のビット。D3-04 の L0 の試験も `Shown` を渡す。
- **門**(本体の作業木、既定の `target/`。ログは git の外の `target/m3/cp1a-fix/integ/`): `scripts/check.sh` は 1 回目で終了コード 0(ワークスペースと drm-ffi と e2e の単体の試験 3130 通過、0 失敗、14 無視。fmt、clippy の 2 つの feature の組、check-deps、check-forbidden、check-spdx、Smithay と drm-ffi の patch の逆当て、shellcheck。時々の落ちは出なかった。その前の統合の回は fmt の 1 か所だけで落ち、cargo fmt で直した)。`scripts/check-cs.sh` は終了コード 0(xunit 266、step 4 の H4 の e2e、step 7 の stage と probe)。`scripts/check-gpu.sh --tier full` は終了コード 0(GPU の試験 2701 通過、20 飛ばし。e2e 408 通過、11 飛ばし。full の段の重い試験 4 通過)。前に `target/locks/no-gpu` はなく、kokewm と kokewm-reap は走っていなかった。デスクトップの指紋は GPU の各回の前後で変わらなかった。統合の赤の L3 の 1 本と、その後の headless の試験 8 本の回も同じ規則で回した。D2 の作業木で path の長さで落ちた `private_services::fixture_private_session_and_system_buses_answer` は本体で通った。
- **R**: この直しのコミット(と同じコミットに入る波 3 の前半)を Codex に見せる。その仕分けで確かな critical / major が出なければ、次の CP(CP-M3-1b)に進む。

## 8. 完了しなかった束

なし。D1–D4 はどれも 1 回で終了コード 0 で完了した。
