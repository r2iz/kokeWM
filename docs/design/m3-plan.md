# M3-0 と M3 の実装計画(草案、第 1 版)

設計書 `architecture-proposal.md` §8 の M3「キャプチャ + ポータル段階1」と、その前に置く準備の段 M3-0 を、実装できる粒度に落とした計画の草案。M4、M5a、M5b、M6 は 13 章に 1 段浅く書く。M2(`m2-plan.md`)の上に作る。下敷きは検証つきの 2 本の調査で、報告と検証が食い違うところは検証の直しを採った。

- 作成: 2026-10-08。
- 前提の状態: ブランチ `m2`、HEAD 1b4fe94 と、M2 を閉じる作業の作業木(COPYING、README.md、C# と GLSL の SPDX、ADR-017–020 など。まだコミットしていない)。M2 は段階 8(U4 の判定、ADR-017–020、Codex の見直し、main へのマージ)が残る。main は M0(7075968)のまま。U4 の kokeWM は動いている。
- 第 1 版(2026-10-08、レビュー 4 観点の後)。観点は事実と実現性(F)、範囲と見積り(S)、設計(A)、危険とセッション(R)。変えたところは 14 章。
- 追記(2026-10-08、M2 の Codex の見直しの後): 1.4、5 章、7.1、11 章、13.5 に、見直しの仕分けが M3-0 と M3 に回した指摘(試験の条件と、新しい候補の Z16、R2b、R4b)を足した。ID(`B<n>-NN`)は見直しの指摘で、記録は `docs/design/m2-codex-review.md`。直しの波の見直し(R)の後に、Z1 に R-01 の条件と patch 5 の試験を、Z12 に R-03 を足した(ID `R-NN` は R の指摘。記録の 12 章)。M2 のマージの前の TTY のセッションで Wayfire が壊れた件の調べの後に、Z12 にデスクトップの CRTC の割り当ての門(B)を、5 章に M3-0 でユーザーと決めること(D)を足した(記録の 14 章の 4)。
- 追記(2026-10-09、M2 の ADR のステータスの確定の後。ユーザーの決定「全部すすめで」): 3 の 2 と Z1 に、ADR-002 の決定 2 を置き換える新しい ADR を、Z10 と 2.1 の 7 と 3 の 40 に、REUSE.toml が覆う生成物の `kokewm.policy.v1.rs` を、H4 に、ADR-020 決定 1 を置き換える新しい ADR を足した。M3-0 に小さな項目 Z17(ADR-009 の関門のカーソル)、Z18(ADR-012 の `geom_bridge` の変換)、Z19(ADR-014 と ADR-020 の補助のコマンドの `posix_spawn`)を足した(5 章、9 章、10 章)。
- 追記(2026-10-09、M3-0 の波 1。ブランチ `m3`、b357d02 の上): Z1(Smithay を cf43a02 に上げ、patch 6 と 7 で B2-02 と B6-06 を直した。ADR-025 の草案)、Z11(ライセンス、adapter の表、unsafe の場所、既定のバスの検査と、オフラインの解決の試し。M3 の新しい crate に取得の要るものはない)、Z5、Z6、Z7(ADR-006、ADR-010、ADR-022 の草案と `.proto` の案)を入れた。結果は 2.1 の 1、5、6、3 の 2、3 の 45、5 章の Z1、Z5–Z7、Z11、10 章に書いた。R-01 の条件(main を Z1 まで explicit sync のクライアントに使わない)は Z1 で終わった。1.1、3、4 章のコードの行番号を、b357d02 と波 1 を当てた木に合わせて直した(引く中身は変えていない)。`SU/` の略は cf43a02 にした。
- 追記(2026-10-09、M3-0 の波 1b の Z12): 試験の基盤を入れた。結果は 2.1 の 8、5 章の Z12 の行と「M2 の Codex の見直しから」の Z12、6.2 に書いた。偽のレンダラの `DeviceLost` は Z2 に任せた(Z12 の行から外した)。
- 追記(2026-10-09、M3-0 の波 1b の統合。ブランチ `m3`、8f81df3 の上): Z12 に、Z2 の最初の波、Z10、Z16–Z19 と、M3 の H1–H3(C# だけ。M3-0 の間に早めに入れた)を合わせた。結果は 2.1 の 2、6、7、2.4、5 章の Z2、Z8、Z10、Z16–Z19 の行と「M2 の Codex の見直しから」の Z2、M3 の表の H1–H3 の行と「M2 の Codex の見直しから」の H1 に書いた。統合で決めたこと: (1) Z2 は次の波で作り直しを続ける。最初の波の「ロストを検出したら今までどおり終了コード 1」は作り直しの波までの途中の段で、2.4 の戻り道を選んだのではない(戻り道のきっかけはまだ起きていない)。(2) `check-spdx.sh` が `third_party/` を見ないことは、ADR-001 の照合の追記の 3(写しの木はそれぞれの LICENSE)のとおりで受け入れた。(3) `Sandbox::env` は `DBUS_SYSTEM_BUS_ADDRESS` を置かず、子の system bus は本物の system bus に落ちうる。今は直さず、Z8 で決める(5 章の Z8 の行)。
- 追記(2026-10-09、M3-0 の Z2 の作り直しの波の統合。ブランチ `m3`、845c47b の上): Z2 の作り直しの波(計画 `target/m3-0/z2-rebuild/plan.md` とその Codex の見直しの triage。ユーザーの決定 Q1–Q7「全部おすすめで」で、Smithay の patch 8 の承認(Q5)を含む)を合わせた。結果は 2.1 の 2、2.4、5 章の Z2 の行と「M2 の Codex の見直しから」の Z2、流れ(波)、7.1、7.2 に書いた。統合で決めたこと: (1) S7(s7-hang)は `RealLoss::Rebuild` の受け入れの関門で、ドライバの報告したロストの既定は S7 まで今までどおり終了コード 1(Q6)(2026-12-10 の注: S7 なしで既定を `Rebuild` にした。J-12539)。(2) s7-hang の道具(koke-render の feature `s7-hang`、計画の C5)と tty-run.sh の s7-hang の実行の種類は、人の判断を待って入れていない。それを名で断る門は入った(7.2)。同じ日にユーザーが進めてよいと決め、後で入れた(7.2 の「2026-10-09 の状態」)。(3) Z2-R0 は i915 の半分だけを読んだ(ADR-021)。ANV の半分は mesa の源を読むまで開いている(Q7 の取得は承認済みで、源はまだ手元にない)。
- 追記(2026-10-09、M3-0 の波 2 の統合。ブランチ `m3`、ee2c9a5 の上): Z3(パスごとの GPU の時刻と取りこぼしの分け方)、Z4(shm を staging へ直接写す、staging の使い回し)、Z14(基準線の表と headless の基準線)、Z8(X5 のスパイクと Sandbox の system bus)と、小さな後続 2 つ(`desktop-fingerprint.sh` が `/proc/net/unix` の行を取りこぼす件、復帰のログの行の固定。ADR-021 の追記)を合わせた。結果は 2.1 の 3、4、6、9、2.2 の 3、2.4、3 の 14、16、46、4.4、5 章の Z3、Z4、Z8、Z14、P7 の行、流れ(波)、6.2、7.1、8 章に書いた。波 1b の統合の (3) は Z8 で閉じた: `Sandbox::env` は既定で Sandbox の system bus の socket を置き(試験が `PrivateBus` の System を起こすまで死んでいる)、`Sandbox::check` は未設定を断る。X5 は 2.4 の止める点に当たらない。統合で決めたことはない。X5 の結果で計画の文と食い違うところ(3 の 46 の Screenshot の書き先、4.4 の名前、P7 の起動し直しの順と環境)は、それぞれの所に日付の注として書き、P6a と P7 の前に CP-M3-0 で確かめる。
- 追記(2026-10-09、S7a の準備。ブランチ `m3`、5b530af の上): `tty-run.sh` に S7a の残りの実行(`s7a-check`、`s7a-baseline`、`s7a-ime`)と筋書き `s7a` を、`tty_report` に s7a-baseline の期待(全部の head の kokeWM の取りこぼしが 0 の条件と、DP-2 の終わりの 60 秒の時刻の表)を足し、`tty-run.sh` の要約の取りこぼしの内訳を `tty_report` の分け方にそろえ、`desktop-fingerprint.sh` を本物のセッションのプロセスだけにした。結果は 2.1 の 9、5 章の Z14 の行、流れ(波)、7.1 に書いた。
- 追記(2026-10-10、CP-M3-0 の Codex の見直しと直し。ブランチ `m3`、5b530af の上。記録 `docs/design/m3-codex-review.md`): 5b530af と main の差分を束 C1–C6 で Codex に見せ(C1、C4、C6 は回し直し)、確かな major を 7 件(C2-02、C3-01、C5-02、C5-03、C5-04、C4-04、C4-07)と minor のうち小さいもの(C2-01、C3-02 の最小、C3-03、C3-04、C5-05、C6 の文書 6 件)を直した。確かな critical はない。S7a の準備(上の追記)も同じ統合に入れた。計画の文に返したもの: 3 の 5 の古い 3 か所に ADR-021 の決定 6、7 が置き換えたと注した(C2-04)、3 の 52(C2-02 の `t_damage`)、5 章の Z2、Z3、Z13、Z14 の状態、流れ(波)と CP-M3-1a、1b の H1–H3(C6-05)、6.2(C3-01、C3-04)、7.1(s7a-lost の各ロストの検査と時計のない実行の FAIL。C4-07)、7.2(道具のビルドの ID。C4-04)、12.1(CP-M3-0 で確かめることの一覧。C6-03)。Z14 の headless の基準線は C2-02 の前の `t_damage` で数えたので、ユーザーの許しを得て取り直す(7.1、12.1 の 9)。直していない minor と M3 に送るもの(C1 の 5 件、C4 の minor 7 件、C3-02 の `SandboxCommand`、C5-01、C5-06)は記録の 6 章。
- 追記(2026-10-10、CP-M3-0 の見直しの R と直しの波 3。ブランチ `m3`、39e5aaa の上。記録 `docs/design/m3-codex-review.md` の 4.7、5.4): 39e5aaa の直しを Codex に見せた R の確かな major R-03(s7a-lost と S7 の黒い時間を次のロストで切る)と minor R-01(起動の途中で終わった試験の daemon の group)、R-04(`desktop-fingerprint.sh` が外すのは試験の実行時ディレクトリだけ)、6 章に回していた C1-03(s7-hang の道具の終わり方の終了コード)、C4-03(`stop_hang` は名前でなく記録した PID で止める)、C4-06(driver と道具の終わりを記録して要求する)、C4-08(= R-05。終わりの時計の行)を直した。計画の文に返したもの: 7.1(s7a-lost の `end.txt` の時計の行、次のロストで切る黒い時間、`lost-driver-exit`、指紋の外し方)、7.2(道具の `result=` と終了コード、`hang-tool.pid`、`hang-tool-exit`、`hang-driver-exit`、S7 の判定)、12.1 の 11。直していないものは記録の 6 章(C1 の 3 件、C4 の minor 4 件、C3-02 の `SandboxCommand`、C5-01、C5-06)。
- 追記(2026-10-10、CP-M3-0 の見直しの R2。ブランチ `m3`、356adab の上。記録 `docs/design/m3-codex-review.md` の 4.8): 波 3 の直し(39e5aaa..356adab)を Codex に見せた R2 の critical 1、major 2 は、仕分けの後どれも minor(R2-01 `stop_hang` の開始の時刻の確かめと TERM の間の PID の使い回し、R2-02 `desktop-fingerprint.sh` が symlink を名前だけで解く、R2-03 C1-03 の試験が道具の `main` の配線を見ない)。確かな critical / major はなく、マージの条件はユーザーの承認のほか満たした。3 件は記録の 6 章に回し、S7 の前に C1-04 と一緒に直す。計画の文に返したものは 12.1 の 11。
- 追記(2026-10-10、CP-M3-0 の閉じと main へのマージ。ブランチ `m3`、6ab8dbd の上): ユーザーが 12.1 と記録(`docs/design/m3-codex-review.md`)の 8 章の問いに「全部おすすめで」と答えた。(1) ADR-021 と ADR-025 を承認済みにし(M3-0 の追記を含む)、ほかの ADR のステータスで「CP-M3-0 で確定する」とした M3-0 の追記(ADR-001、002、005、008、011、012、014、015、016、020)を確定した。ADR-022 の決定 20(案)は M4 で、ADR-023 は M3 の完了で確定する(変わらない)。(2) Z4 の idle の staging の上限(4 本、128 MiB、使われずに 600 の完了した submit で放す)は今の値のまま。(3) X5 の結果を計画の文にした: 3 の 46(Screenshot は `/` のない名前だけを受け、写真のディレクトリか HOME に `O_EXCL` で書き、`$XDG_RUNTIME_DIR` は許す所から外す)、4.4(`org.gnome.ScreenSaver` と `org.gnome.Shell` は取らない)、3 の 16 と P7(Access は gnome に振らない。kokeWM の再起動では xdp-gnome と xdg-desktop-portal の両方を起動し直し、`XDG_SESSION_TYPE=wayland` を足す)。(4) 見直しの C1-04 は (a): s7-hang の道具を 15 秒にする(7.2 の条件の文は 15 秒のまま。道具の直しは S7 の前に R2-01–R2-03 と一緒に別の作業で)。(5) Z14 の headless の基準線の取り直し(`#[ignore]` の `headless_baseline`)を許した(7.1)。(6) C6-01 で外した Mutter の名前と型の一覧は 8bab43e の履歴に残し、履歴は書き換えない(ADR-001)。(7) `main` を 6ab8dbd に進めた(`git fetch . m3:main` で早送りした。`git merge --ff-only m3` と同じ結果で、作業木を切り替えない)。CP-M3-0 はこれで閉じた。次は S7a と、CP-M3-0 の直後から始める波 2(流れ(波))。結果は 3 の 16、3 の 46、4.4、5 章の Z2、Z4、Z13、P7 の行、流れ(波)、7.1、7.2、8 章、10 章、12.1 に書いた。
- 追記(2026-10-10、CP-M3-0 の閉じの波。ブランチ `m3`、6ab8dbd の上。記録 `docs/design/m3-codex-review.md` の 5.5、7.3): 決定の後、S7 の前に直すとした見直しの minor を 1 つの波で直した。C1-04 の (a)(s7-hang の道具のパスは `hang::HANG_PASS` の 15 秒。7.2)、R2-01(`stop_hang` は pidfd でだけ TERM を送る)、R2-02(`desktop-fingerprint.sh` は実機の読み取りで基準とプロセスのパスを `realpath -e` で解く)、R2-03(`hang::run_pass` が道具の終了コードを持つ)、C1-05(`Tracked::move_to`)、C4-01(`gate-env.sh` が symlink の `gate-run` と `bus` を断る)、C4-09(`check.sh` はどの引数も断る)、C4-10(`check-spdx.sh` は行全体のタグの行だけを数える)。どれも赤の試験から。Z14 の headless の基準線も取り直した(7.1。C2-02 は取りこぼしを原因の間で動かしていない)。直していないものは記録の 6 章(C1-01、C3-02 の `SandboxCommand`、C4-02、C5-01、C5-06)。6ab8dbd の後のこのコミットは Codex に見せていない。次の `main` へのマージの前に、これを含む `m3` の差分を Codex の見直しに出す(記録の 10 章)。
- 追記(2026-10-10、M3 の波 2 の統合。ブランチ `m3`、979cf22 の上): 波 2 の 5 つの作業(C0、T1 と C1、R2、K2 と P1 の設定の見本、R2b と R4b)を、それぞれの軽い見直しの後に合わせた。結果は 5 章の C0、C1、T1、P1、K2、R2、R2b、R4b の行と流れ(波)に書いた。作業者と見直しと統合の判断は `docs/design/judgment-log.md` の 10 章(J-170–J-260)。C1 の見直しが足した Smithay の patch 9(カーソルのセッションの 2 度目の `get_capture_session` をプロトコルエラーにする。直す前は kokeWM が panic した)は、CP-M3-1a でユーザーの承認を待つ。統合で、`tty-run.sh` の `hang_driver` が道具を起こした後に外から開始の時刻を読み、すぐ終わった道具が回収された後だと `hang-tool.pid` の開始の時刻が空になる競りを直した(道具の前に、`timeout` に exec する subshell が自分を書く。7.2)。また、統合の GPU の門で落ちた koke-gpu の `churn_import_upload_draw_drop_returns_to_baseline` を、idle の staging(Z4)が GPU の速さに依らず基準線に戻る形に直した(J-260)。
- 追記(2026-10-10、M3 の波 3 の前半と CP-M3-1a の直し。ブランチ `m3`、5cf31a4 の上): 波 3 の前半の 3 つの作業(P2 と P3、H4 と Z7b、R1 と Z5b と R5。どれも 979cf22 から作り、軽い見直しの後)と、CP-M3-1a の Codex の見直し(6ab8dbd..7050950。記録 `docs/design/cp-m3-1a-review.md`)の直しの 3 つの束(D1、D2、D3D4。5cf31a4 から)を合わせた。結果は 5 章の P2、P3、H4、R1、R5、Z5b、Z7b、H5、R4b の行と流れ(波)、7.0、10 章に書いた。判断は `docs/design/judgment-log.md` の 13 章(J-302–J-387)。H4 は B5-03 と B5-04 と新しい ADR が残る。Smithay の patch 10 と 11(D2-1、D2-2)は patch 9 と一緒にユーザーの承認を待つ。`VIRTUAL_KEYBOARD` を `ORDINARY` に入れたこと(R5)もユーザーの承認を待つ。統合で、Z5b の `Shown` を波 2 の headless のフリップにも渡した(赤から。J-383)。`main` は 6ab8dbd のまま。次のマージの前に、この波と直しを含む `m3` の差分を Codex に見せる(記録の 7 章)。
- 追記(2026-10-10、M3 の波 3 の後半。ブランチ `m3`、21722e5 の上): 波 3 の後半の 3 つの作業(P4 と R3 と R4、H4 の残りと H5、C2。どれも 21722e5 から作り、軽い見直しの後)を合わせた。結果は 5 章の C2、P4、R3、R4、H4、H5 の行、「M2 の Codex の見直しから」の H4 と H5、流れ(波)とチェックポイント、3 の 29(SIGTERM の印の規則、見張りの始まりの限界、watch が無効のときの Compiler)に書いた。判断は `docs/design/judgment-log.md` の 15 章(J-416 から)。新しい ADR-026(ADR-020 決定 1 を置き換える草案)。R3 と H5 は波 4 から早め、C3 と P1 の e2e とカーソルのセッションは波 4 に回した。CP-M3-1a の D3-03 は C2 で、D4-02 の錠は H5 で閉じた(`docs/design/cp-m3-1a-review.md`)。H4 の見直しが CP-M3-1b に送った 3 つの項(メモリの上限、見張りの始まりの限界、SIGTERM の規則)は決めたが、CP-M3-1b で確かめる。統合の GPU の門で、H4 の試験の補助の競り(group の SIGTERM が member の `trap` より先に届く。負荷の下だけ)を赤から直した(J-488)。作業木で落ちた private_services のバスのフィクスチャは本体で通った(J-489)。`main` は 6ab8dbd のまま。次のマージの前に、この波を含む `m3` の差分を Codex に見せる。
- 追記(2026-10-10、M3 の波 4。ブランチ `m3`、7d05bff の上): 波 4 の 3 つの作業(Cap: C3、カーソルのセッション、C4。PW: P5 と P1 の e2e。Portal: P6a、P6b、P7、P4 の残りの `PORTAL_DIALOG` の積み方と、R3、R4 の e2e。どれも 7d05bff から作り、軽い見直しの後)を、その順に合わせた。結果は 5 章の C2、C3、C4、P1、P4、P5、P6a、P6b、P7 の行、流れ(波)とチェックポイント、6.1 の e2e の一覧に書いた。判断は `docs/design/judgment-log.md` の 17 章(J-492 から)。ADR-024 の決定の番号は P5 が 13、14、Portal の分が 15–19(J-548)。Portal の作業は /home の空きが 40 GB を割って止まり、最後の回の門を回していないので、この木の門は統合で回した。P5 の面を待っていた P7 の e2e の 2 つ(`nested_xdp_gnome_contract`、`nested_portal_restore_token`)は統合で書いた(全部の段。J-551)。統合で決めたこと: キャストのスケジューラの鍵は `Paced::Frames`(J-547)、窓のキャストとカーソルのメタデータと窓の撮りを C3 とカーソルのセッションにつなぐのは次の波(J-553)。次は CP-M3-1b の直し → CP-M3-2 → 全部の段の e2e → S7。
- 追記(2026-10-10、CP-M3-1b と CP-M3-2 の直し。ブランチ `m3`、3bec7fa の上): CP-M3-1b の Codex の見直し(21722e5..80208d5。束 E1–E3。記録 `docs/design/cp-m3-1b-review.md`)と CP-M3-2 の Codex の見直し(7d05bff..3bec7fa。束 F1–F3。記録 `docs/design/cp-m3-2-review.md`)の確かな critical と major を全部直した 6 つの束(E2 と E3 は 7d05bff から、E1 と F1–F3 は 3bec7fa から作り、軽い見直しの後)を、E2、E3、E1、F1、F2、F3 の順に合わせた。直したもの: E1(image-copy の dmabuf は読み手と書き手をループで待ってから乗り GPU では待たない、別名の描き先はそのキャプチャだけ断る、描かないフレームのカーソル、描いた時の transform、`BufferRing` の lease)、E2(security-context の listen の fd、ServiceChannel の caps、バスの呼び出しの期限)、E3(C# のホストのメモリの規則、昇格の報告、命令の列の見張り、点のあるディレクトリ)、F1(カーソルのセッションの overflow と leave、オフスクリーンの L3)、F2(メタデータのカーソル、窓のキャスト、P5 と P1 の e2e の強さ)、F3(restore token の e2e を各 3 回の起こし直しに)。結果は 5 章の C3、P5、P7 の行と流れ(波)とチェックポイントに書いた。判断は `docs/design/judgment-log.md` の 18 章(J-559 から。束の番号の重なりを振り直した。J-633)。**CP-M3-1b と CP-M3-2 は閉じた**。後に回した minor は二つの記録の 5 章(E2-4、F1-03、F1-04、F1-05、F1-07、F2-1、F2-2、F2-4、F2-8、F3-01、F3-02、F3-03、F3-05)。Smithay の patch 9–12(12 は E2 で足した security-context の `invalid_listen_fd`)は M6 まで進める goal の下で採った(ADR-002 決定 4 のユーザーの承認は goal の後にまとめて見せる)。統合の門(`check.sh`、`check-cs.sh`、`check-gpu.sh --tier full`)は通った。全部の段の最初の回で、F2 の推測したダイアログのキーの `nested_xdp_gnome_window_cast` が落ち、キーを直した 2 回目で全部が通った(J-636)。F3-04 の赤は写しの作業木の全部の段で見た(J-637)。次は、全部の段の e2e(M3 の受け入れの前に回し直す)、ユーザーが TTY で回す S7a と S7、S7a の結果しだいの Z15、M3 の受け入れ。`main` は 6ab8dbd のまま。
- 追記(2026-11-06、受け入れの形の決め直し。出どころ U。judgment-log 89 章の J-5120–J-5123): **S7a と S7 は回さない**。ユーザーは S9、S10、S11 を分けて回さず、M6 の完成ビルドで 1 回の軽い受け入れにまとめた(自動の煙の試験 s11-check、既定を決める s9-sched の A/B と overlay の数。約 40–60 分。あとは乗り換えて使いながら直す)。S7a、S7、S8 は回さず、S8 の乗り換えの判断は「乗り換える」で決まった。このマイルストーンの TTY のセッション(S7a の測りの土台、S7 の root の `preempt_timeout_ms=0` による本当のロスト)は別に回さず、作業木 `target/session-s7a` は使わない(消すのはユーザーに聞いてから)。

略: `SU/` = `third_party/smithay/`(cf43a02 と kokeWM の patch 7 つ。M3-0 の Z1(2026-10-09)から。Z2 の作り直しの波(2026-10-09)から patch 8 つ(8 は `ContextId::retire`。ADR-002 の追記)。第 1 版は 928d4a9 と patch 4 つで書き、行番号は 2026-10-09 に cf43a02 の写しで直した)、`KW/` = `~/git/kokeWM/`、`WF` = `~/.config/wayfire.ini`、`調査 A` = `target/m3-plan/research/m3-m6-risks-and-hot-reload.json`(risks、hot-reload、shaders、install の 4 本)、`調査 B` = `target/m3-plan/research/csharp-and-status.json`(delivery、what-is-csharp、m2-status、project-status の 4 本)。コードのパスは `crates/kokewm-core/src/` を `core/` と略す。`F3`、`S1`、`A2`、`R7` などはレビューの番号(14 章)。

## 0. 要約

- **M3-0 は M3 の前の準備の段**。中身: Smithay の上げ(最初のコミット)、その直後にデバイスロストからの復帰(古いデバイスを確実に落とし、KMS の側は残す)、パスごとの GPU の時刻と取りこぼしの分け方、shm の staging への直接の写し、ADR-006(時間。実装は M3)、ADR-010(キャプチャ)、ADR-021(ロスト)、契約 v2 の設計(設計だけ)、xdp-gnome 50 のスパイク X5、C# のホットリロードの計測 X4(済み。3 の 29–30)、置き場の土台、依存とライセンスと unsafe の検査、試験の基盤(アドレスを明示した専用のバスと最小の PipeWire)、ディスクの整理。S7a で合成器のせいの取りこぼしが出れば、キャプチャのエンジンの前に直す(Z15)。
- **M3 は「画面を取れる、共有できる」の関門**。範囲は設計書 §8 の M3(キャプチャ、PipeWire、Mutter 互換 D-Bus、スクリーンショット)に、toplevel の外向きの一覧、C# のソースのホットリロード(決定 3)、M2 から回した 5 項目(xdg-foreign v1、headless のバックエンド、logind の delay inhibitor、security-context、wtype の keymap)、インストールの置き場の前半、M3-0 から回した実装 2 つ(Z5b、Z7b)を足したもの。
- **進め方(決定 7)**: M2 を閉じる → M3-0 → **S7a**(短い TTY)→ M3 → **S7**(TTY)→ M3 を閉じる(Codex の見直し、main へのマージはユーザーの承認)。日常は Wayfire(決定 1)。GPU の試験と e2e は kokeWM のセッションの外で、門(3 の 42)の下で回す。
- 大きな裁定(3 章):
  - デバイスロストで終わらず、VkDevice から上を「デバイスの世代」で作り直す。クライアントは切らず、KMS の鎖(DrmCompositor、GBM の BO、FB)は残す。
  - カーソルを FP16 のシーンから出し、カーソルの FP16 のタイルでブレンド空間で重ねる(共有のパイプラインのレイアウトは変えない)。これがキャプチャ、M5a のカーソルプレーン、M6 のデコレーションカーソルの共通の土台になる。
  - HDR の出力のキャプチャは M5b まで clip する(今の DP-2 は SDR の 144 Hz)。
  - toplevel の外向きの一覧は 1 つ(`wm::export`)にし、ext-foreign-toplevel-list、Introspect、M6 の wlr-foreign-toplevel に流す。キャプチャ中の隠れた窓は、キャプチャの時計で frame callback に答える。
  - ポータルは、xdpw 0.8.4 を ext-image-copy-capture の上の暫定の経路に先に使い、Mutter 互換 D-Bus と xdp-gnome 50 は X5 の後に作る。D-Bus の面は portal の backend にだけ答える。
  - 契約 v2 は M3-0 で 1 回設計し、実装は各部分を使うマイルストーンでする。パッケージは `kokewm.policy.v1` のまま足し算で育て、版は機能の段、handshake の形は凍結する。
  - C# のソースのホットリロードは、ホストの中の Roslyn と collectible ALC の世代で行う。合成器の中に .NET は入れない(§6.11 のまま)。場所は kokeWM が環境変数で渡し、ホストは自分で探さない。
  - 試験と開発の実行は、既定のバスと PipeWire に落ちない(アドレスを明示する)。
- 新しい crate: `koke-dbus`(D-Bus の面)、`koke-pipewire`(PipeWire のストリーム)。新しい外部の依存: zbus 5.14(MIT)、async-channel 2.5、pipewire / libspa 0.10(MIT)、png、sha2(async-channel、png、sha2 は MIT OR Apache-2.0)。C# に Microsoft.CodeAnalysis.CSharp(MIT。決定 3 の 1 回の restore は X4 で済み、5.9.0 に固定)。
- ユーザーのセッション: S7a(TTY、20–30 分。任意の再確認は別に 15 分。決めること 2)、S7(TTY。S7-1 キャプチャの芯 60 分と S7-2 残り 30 分。形は決めること 8)、U5(任意。ネストのホットリロード、15 分)。
- 見積り: 集中作業で M3-0 が 7.25–8.85 週(+ S7a 次第の Z15 0–1.5 週、予備 0.5–1 週)、M3 が 20–23.75 週 + 予備 1.5–3 週。M2 の暦の割合はセッションと CP のレビューを含むので、暦で M3-0 は 1.5–2.5 日(S7a を含む)、M3 は 3.5–6 日(S7 を含む。推論)。そのほかに M2 を閉じる作業(Codex の見直しと直し、マージ)に 1–3 日。律速はユーザーのセッション、決めることの往復、Codex のレビュー。
- おまけ(決定 8)のデコレーションカーソルは M6 で作る。契約 v2 に宣言の場所を取り、C0 のカーソルのタイルで合成して描く。普通のカーソルは M5a から SDR の出力でカーソルプレーンに載せる(今は全部が合成。ADR-009 決定 1)。

## 1. 前提

### 1.1 HEAD にあるもの(短く。調査 B project-status と m2-status の検証で確かめた)

| 部品 | HEAD の状態 | M3-0 / M3 で足すもの |
|---|---|---|
| レンダラ | FP16 のシーン、encode、1 フレーム 1 submit。パスごとの GPU の時刻はない。デバイスロストは `Stop::Fatal` で終了コード 1(`core/app/tty.rs:1122-1124`、`core/app/nested.rs:470-472`)。どの GPU のオブジェクトも `Rc<DeviceShared>` を持ち、デバイスを生かす(`crates/koke-gpu/src/device.rs:140-145`) | Z2、Z3 |
| GPU の時点 | `GpuPoint` は装置を持たない u64(`crates/koke-resource/src/retire.rs:18-21`)。`in_flight`、completion、stats、presenter、render_state、vk_smithay の fence と view が持つ | Z2 |
| カーソル | xcursor と cursor-shape。全部の出力で合成し、FP16 のシーンに入る(ADR-009 決定 1、5。`core/elements/overlay.rs:174`)。カーソルプレーンはない。共有のパイプラインのレイアウトは sampler 1 つ(set 0、binding 0)と push 128 B(`crates/koke-gpu/src/spirv_iface.rs:1-7, 27-28`) | C0 |
| shm | damage の行だけを写す。DP-2 の 4K で 5–6 ms のフレームが残る(M2 の F6 は一部) | Z4 |
| koke-timing | `ClockActions { render, send_client_frames, timer, alarm, … }`(`crates/koke-timing/src/clock.rs:81`)。目標の提示時刻を出さない。どの出力にも見えない surface には FallbackTimer が約 1 Hz で答える(`crates/koke-timing/src/fallback.rs:12-18`) | Z5、Z5b、C3 |
| ポリシーの契約 | `PROTOCOL_VERSION = 1` の完全一致(`crates/koke-policy/src/session.rs:12, 147`)。`Hello` と `Welcome` は field 1 に `protocol_version`(`proto/kokewm/policy/v1/policy.proto:385-394`)。要求と事象の前に、World が変わっていれば丸ごと送り直す(`core/app/policy/remote.rs:274`)。World に `Point pointer = 7`(`:123`)。UI の木に 100–199 の予約(`:225, :382`)。EffectRequest はない。解けない FromPolicy は WARN で捨てる(`core/app/policy/remote/channel.rs:111-117`) | Z7(設計)、Z7b |
| C# のホスト | publish した `Koke.Policy.Default.dll` を `env DOTNET_EnableDiagnostics=0 dotnet` で起動(`scripts/policy-host.sh:78`)。Default が exe で Host がライブラリ。ソースの読み込みも監視もない。利用者のコードの例外を捕まえない(`policy/Koke.Policy.Host/PolicySession.cs:41, 62, 64, 66`。M2 を閉じる作業の SPDX の 1 行の後の番号)。終了コードは 0(kokeWM が閉じた)、1、2 だけ(`PolicyHost.cs:15`)。SDK の公開の型は Wire.V1 の生成の型(`policy/Koke.Policy.Sdk/IPolicy.cs`) | H1–H5 |
| 特権 | `ClientCaps` は 4 ビット(`core/app/client/caps.rs:23-37`)。IM と VK だけが特権の子に限られる | C1、R4 |
| キャプチャ、D-Bus、PipeWire | ない。zbus も pipewire も依存にない。製品のレンダラに GPU からの読み戻しはない(`ExportMem` は testkit だけで、待つ。`core/vk_smithay/renderer.rs:391-394`) | C、T、P |
| unsafe | workspace は `unsafe_code = "deny"`。許すのは koke-gpu の FFI のモジュールの宣言、koke-render の `PipelineKind::shaders`、kokewm-core の `ShmBuffer::copy_rows` だけ(`scripts/check-deps.sh:16-21, 48-90`。Z11 の後の表には、計画の `ShmBuffer::write_rows` と koke-pipewire の `spa_fill` もある) | Z11 |
| 置き場 | config のディレクトリだけ(`core/config/load.rs:31-39`、`core/app/config.rs:198-202`)。データ、状態、キャッシュは見ない。インストールの仕組みと .desktop はない。COPYING と README.md は M2 を閉じる作業で入る | Z10、K2 |
| WM | スナップは Rust(`core/wm/snap.rs`、`core/app/interactive/snap.rs`。1b4fe94)。§0 の「スナップは後でポリシーとして足す」から外れている | 3 の 33 |
| Smithay | 928d4a9(2026-09-25)を `third_party/smithay` に写し、patch 4 つ(syncobj の Drop、commit し直しの release point、popup の pre-commit hook、落ちた commit の release point)。xdg-foreign は Smithay の `XdgForeignState`(v2 だけ)を使う(`core/app/globals/shell.rs:21, 31, 44`) | Z1、R1 |

### 1.2 ユーザーの決定(2026-10-08。すべて推奨どおり)

1. M3〜M6 の間、日常は Wayfire に戻り、kokeWM は決めた時間のセッションだけで使う。GPU の試験と e2e はその外で回す。
2. デバイスロストからの復帰を M3-0 の最初に作る。
3. C# のホストに Roslyn(Microsoft.CodeAnalysis.CSharp、MIT)を入れるため、nuget.org からの restore を一度だけ許す。版を固定し、以後は `--no-restore`(M2 の決めること 3(a) と同じ扱い)。
4. 利用者が書く任意の GLSL のシェーダは、デバイスロストからの復帰、試用中の隔離、遅さの見張りがそろった後(M4 の後)に入れる。それまで(M3 と M4)は組み込みのシェーダとパラメータだけ。
5. M4 の効果の一覧は、ユーザーの今の Wayfire の構成に合わせる(13.1)。
6. マイルストーンごとの TTY のセッションを関門として残し、M4 の後に Wayfire から乗り換えるかを決める。M5 は M5a(予測のスケジューラ、VRR、直接スキャンアウト、カーソルプレーン。SDR)と M5b(色の管理、HDR のクライアント、YUV)に分ける。
7. 進め方: M2 を閉じる(U4 の判定、ADR-017–020、Codex の再レビュー、main へのマージ。マージはユーザーの承認)→ M3-0 → M3 → M4 → M5a / M5b → M6。
8. おまけ: 「普通のカーソルは今まで通りのハードウェアカーソルでいいですが、カスタムデコレーションカーソル(C#で定義)も動作できるようにしてください。これはおまけです」。事実: 今の kokeWM はカーソルをすべて合成している(ADR-009 決定 1)。普通のカーソルは M5a でカーソルプレーンに載せる(SDR の出力。HDR の出力は ARGB8888 の制約で合成のまま)。C# で定義するデコレーションカーソルは合成で描く(13.4)。

注(第 1 版): 決定 1 の「外で回す」GPU の試験が hang すれば、同じ A770 の Wayfire とユーザーの GPU のアプリにも及びうる(1.3。守りは 3 の 42)。決定 2 の「最初」の読み方は 3 の 1。決定 4 のとおり、利用者の GLSL は M4 の後、前提がそろってから入れる(11 章、13.5)。決定 4 の元の文には「M3〜M6 は組み込みだけ」とも読める言い方があったが、ユーザーが答えた問いは「M4 が終わってから」なので、そちらを採った(2026-10-08 にユーザーに確かめた)。

### 1.3 環境の事実

- portal: xdg-desktop-portal 1.22.1、xdg-desktop-portal-gnome(xdp-gnome)50.0、xdg-desktop-portal-wlr(xdpw)0.8.4、-kde 6.7.5、-gtk 1.15.3。mutter と gnome-shell 50.5 は入っているが使っていない。
  - xdp-gnome 50 は設計書 §6.4 で未検証。バイナリの文字列には ServiceChannel.OpenWaylandServiceConnection、Introspect.GetWindows、Shell.Screenshot、DisplayConfig(GetCurrentState、ApplyMonitorsConfig、MonitorsChanged)、ScreenCast の RecordMonitor / RecordWindow / RecordArea / RecordVirtual、`cursor-mode` がある。Shell.Screenshot は Screenshot、ScreenshotArea、ScreenshotWindow のほかに InteractiveScreenshot、PickColor、SelectArea、FlashArea を呼び、`org.gnome.Shell` の ShellVersion を読む。`disable-animations` はない。ServiceChannel がなくても「portals dialogs may missbehave」と WARN して続く(調査 A risks 3 の直し)。InputCapture と RemoteDesktop も参照するが M7+ で、portals.conf で外せる。`gnome.portal` は `UseIn=gnome`。
  - Arch の mutter 50.5 は `org.gnome.Mutter.*` の D-Bus のインターフェースの XML を入れない(`pacman -Ql mutter` は gschema とキーバインドの XML だけ。`/usr/share/dbus-1/interfaces/` の GNOME の分は gnome-shell の `org.gnome.Shell.{Introspect,Screenshot,Screencast,…}.xml`)。xdg-permission-store(`org.freedesktop.impl.portal.PermissionStore`)は D-Bus 起動のサービスとして入っている。
  - xdpw 0.8.4 は ext_image_copy_capture、ext_foreign_toplevel_list、ext_foreign_toplevel_image_capture_source_manager_v1 を話す。WF のセッションは ScreenCast と Screenshot を wlr に振っている(`~/.config/xdg-desktop-portal/Wayfire:wlroots-portals.conf` の `org.freedesktop.impl.portal.ScreenCast=wlr` と `org.freedesktop.impl.portal.Screenshot=wlr`、WF の autostart の `xdg-desktop-portal-wlr -r`)。
  - kokeWM の見本 `kokewm-portals.conf` は `default=kde` だけ(`data/kokewm-portals.conf`。ユーザーの `~/.config/xdg-desktop-portal/` にも同じもの)。
  - gnome-shell が D-Bus 起動の helper(org.gnome.ScreenSaver、org.gnome.Shell.Screencast。どちらも gjs)を持つ。セッションのバスはログインごとでなくユーザーごとなので、同じユーザーの他の GNOME のセッションも同じ名前を取り合う。kokeWM が org.gnome.* の名前を取るので、ぶつからないかを X5 で見る(調査 A risks 21、22)。
- GPU: A770(i915)。rcs0 と ccs0 の preempt timeout は 7500 ms(DG2 は render と compute が reset の領域を共有する)、bcs0 は 640 ms、heartbeat は 2500 ms。暴走したフラグメントシェーダは少なくとも約 7.5 秒、画面全体(合成のカーソルも)を止める。ANV は自分の batch が hang したときだけでなく、reset のときに batch が飛んでいただけでもデバイスロストにする(`batch_pending`)。他のアプリの hang で kokeWM が落ちうるし、kokeWM の試験の hang で Wayfire や他のアプリが落ちうる。GuC の reset の範囲は A770 で未確認(調査 A shaders 3 の直し)。
- ディスク: `/home` は 94 %(1.8T / 1.9T)、空きは 112 GB(2026-10-08)。`target/` は約 103 GB で、うち `target/debug` が 89 GB。作業者ごとの target はこれを掛け算で増やす。
- Smithay: ピンの 928d4a9 は 2026-09-25 で、13 日前。upstream はそれから約 18 コミット(09-26 以降の 16 と、09-28 の 30eb0c8「drm: don't try to become master on a render node」と 0decc2b「xdg-decoration: send invalid_mode」)。kokeWM に効くのは keyboard の「modifiers after key」(5a7e248)、image-copy の duplicate_frame(5ed5986)、xdg-decoration の invalid_mode、負の toplevel の size hint の誤り、wl_region の守り。VK の作り直し(7454d68)、IM の unavailable、TI の hook は、kokeWM が自前の IM、TI、VK のプロトコル(`core/protocols/`)を持つので効かない(調査 A risks 2 の直し)。ADR-002 の週次のカナリアは作っていない。`~/.cargo/git/checkouts` の Smithay は 928d4a9 だけで、上げるには取得が要る。
- キャプチャの道具: OBS 32.2.2、chromium 153、firefox 157、pipewire 1.6.9、wireplumber 0.5.18、gst-plugin-pipewire、grim 1.5.0(ext-image-copy-capture と `-T`)、slurp、wf-recorder 0.6.0、vesktop(vesktop-electron-git。Discord の Electron の版)。lswt と wlrctl は入っていない。wtype 0.4 は入っているが、リポジトリのコードとスクリプトでは使えない(`scripts/check-forbidden.sh`)。flatpak 1.18.4 は入っているがアプリはない。intel-media-driver と vpl-gpu-rt(QSV)が入っている。
- ユーザーの OBS の設定(`~/.config/obs-studio`。読むだけ): シーンの集まり 1 つ、QSV のエンコーダ(`Encoder=obs_qsv11_v2`、`RecEncoder=obs_qsv11_av1`)、録画の先はホームのディレクトリ(`~`)。
- ユーザーのサービス(読むだけ): ユーザーの通知のサービス(有効。本物のセッションのバスで `org.freedesktop.Notifications.Notify` を BecomeMonitor で拾い、TODO の抽出に渡す)とユーザーのライフログのサービスが動いている(2026-12-16 の注: この 2 つのサービスの名は、公開の前に一般の言葉に替えた。この文書のほかの 4 か所の通知のサービスの名も同じ)。`org.freedesktop.Notifications` を名乗る D-Bus 起動のサービスは mako、swaync、plasma(`plasma_waitforname`)、xfce4-notifyd などがある。`~/.local/share/flatpak/db/screencast` にユーザーの Wayfire の画面共有の restore token がある。
- .NET: SDK 10.0.112、runtime 10.0.12。SDK に ReadyToRun 済みの Roslyn 5.0.0-dev(`/usr/share/dotnet/sdk/10.0.112/Roslyn/bincore`)、targeting pack 10.0.12(`/usr/share/dotnet/packs/Microsoft.NETCore.App.Ref/10.0.12`)。並行の X4 が決定 3 の 1 回の restore を使い(2026-10-08 01:07、nuget.org だけ)、Microsoft.CodeAnalysis.CSharp `[5.9.0]` に固定した。NuGet のキャッシュに増えたのは microsoft.codeanalysis.csharp 5.9.0、.common 5.9.0、.analyzers 5.9.0-1.26328.17 の 3 つ(`target/m3-x4/results/nuget-packages-after.txt`。この一覧は 2026-12-13 に公開のために証拠のアーカイブから除いた)。Arch の大きさは dotnet-sdk 357.96 MiB、dotnet-runtime 73.59 MiB、dotnet-targeting-pack 50.88 MiB。
- crate のキャッシュ: zbus 5.14.0、zvariant 5.10.0、async-io 2.6.0、async-channel 2.5.0、pipewire 0.10.0、libspa 0.10.0、png 0.17.16 と 0.18.1、sha2 0.10.9、wayland-protocols-plasma 0.3.12、taffy 0.12.1、cosmic-text 0.19.0、swash 0.2.9、fontdb 0.23.0、harfrust 0.5.2、cssparser 0.37.0(MPL-2.0)、self_cell 1.2.2(Apache-2.0 OR GPL-2.0-only)。async-channel、png、sha2 は `Cargo.lock` にまだない。pipewire-sys は bindgen で作り clang が要る(23.1.1 が入っている)。python-dbus 1.5.0 と python-gobject 3.56.3 が入っている。オフラインで解けるかは cargo で試していない。
- 出力の設定: kanshi は `outputs.toml` が代わる。HDR の 60 Hz の規則は `config.toml` の `[outputs] hdr_max_refresh_hz` で緩められる(2026-12-15 に、この項を決めに要る所だけに縮めた)。
- 取りこぼしの基準線: S5(debug のビルド)で DP-2 は 13126 回のうち 3196 回の取りこぼしで、2160 は遅れて始まり、1036 は間に合って始まった(1036 のうち 610 は次の vblank の後の commit、426 は vblank の約 1 ms 前の commit で GPU が間に合わない。m2-plan 15.9)。S6 の s6-ime(session のビルド)でも DP-2 は 476 / 6882(363 は遅れて始まった)。キャプチャなしでも 0 でない(調査 B project-status 11)。
- 試験の時間: 最後の関門で GPU と core の試験 2223 本が約 63 秒、e2e 291 本が直列で約 170 秒。

### 1.4 M2 を閉じる作業で片付けるもの(M3-0 の前提)

- U4 の判定、ADR-017–020、Codex の見直し、main へのマージ(ユーザーの承認)。Codex は 2026-10-11 00:04 から使える。見直しの範囲は Claude だけで見たコミットの全部(M1a、M1b と、M2 の 7b648a9..1b4fe94。M2 の波 8 と 9 はレビューがなく、スナップは軽いレビューだけ。調査 B m2-status の脱落)。main..m2 は約 40 万行(うち Smithay の写しが約 11 万、文書が約 5.7 万)なので、subsystem ごとに分けて出し、済んだ範囲と残りを記録する(8 章、2.4、決めること 11)。
- 調査で見つかった M2 の残り: 付録 A の Mod+O / Shift+Mod+O がどちらのポリシーにもない、e2e の `nested_lock` がない、完了条件 3 の hotplug の回数(ユーザーの求めで抜き差しを 1 回にした)を改める、architecture.md と m2-plan 15.11 の「L3 は回していない」(21:59 に通った)、15.10 の実機の再確認。ADR-002 の patch の数と `third_party/smithay/README.md`、COPYING と README.md、C# と GLSL の SPDX は m2-plan 15.12 の片付けで済んだ(作業木)。U4 が覆わなかった再確認は S7a に任意で入れる(7.1)。
- M1a / M1b の完了の文書(`target/m1a-completion-pending.md`)は、ユーザーの指示どおり後に回したまま。(2026-10-08 に書いた: m1a-plan の段階 5 の 13、m1b-plan の 15 章、証拠の `m1a-u1/` と `m1a-tty-s3final/`、設計書の v0.5 の注。M1a / M1b の ADR の照合は、ADR ごとの「M2 の完了の照合」の追記。ステータスはマージのとき)(2026-10-09: ADR のステータスはユーザーが承認した。`docs/adr/README.md`)
- Codex の見直しは 2026-10-08 に回した(上限は同じ日に戻った)。10 の束がすべて済み、直しの波 1(e1b4cb6)と波 2(47ca2f8)を入れ、R(直しの波を Codex に見せる。4 件)の後に波 3 を入れた。ユーザーの決定(2026-10-08。すべて推奨どおり)で、B2-02 と B6-06 は Z1 で直す(B2-02 はマージの条件 2 の例外。R の Codex は、main が Z1 まで explicit sync のクライアントに使われない間だけ受け入れられるとした。R-01)。残りは R2(波 3 の差分)の仕分け、波 3 のコミット、マージの前の短い TTY のセッション(波 2 の drm-ffi の写し。B3-01)、マージ(`docs/design/m2-codex-review.md` の 14 章、m2-plan 15.14)。(2026-10-08: R2 は新しい指摘なし、波 3 は 96b6baf、TTY のセッションは済んだ。そのセッションで Wayfire が壊れた件は、kokeWM の回帰でなく、Wayfire の wlroots 0.20.2 が VT の pause をまたいで古い CRTC の割り当てを持ち越すことと、`tty-run.sh` のデスクトップの VT の取り違えと分かった。`tty-run.sh` の直し A と C はマージの前に入れた。割り当ての門 B は Z12、D は M3-0 でユーザーと決める。マージはユーザーが決める)仕分けが M3-0 と M3 に回したものは、5 章の 2 つの表の後の「M2 の Codex の見直しから」。

## 2. 目標と完了条件

### 2.1 M3-0 の完了条件

1. **Smithay**: 新しい rev に上がり、patch 4 つは当て直すか、upstream が同じ直しを入れたものは外した。`check.sh`、`check-cs.sh`、`check-gpu.sh` と、IME、VK、キーボードの e2e が通る。(2026-10-09、Z1: 満たした。cf43a02 に上げ、patch 1–5 は外さずに当て直し、6 と 7 を足した。3 つの門と IME、VK、キーボードの e2e が通った)
2. **デバイスロスト**: 偽の注入で、L2 の 100 回と L3 の 100 回(本物の VkDevice を作り直す。commit しない layer の surface を置いたまま)の後、クライアントの切断が 0、validation の問題が 0、台帳が基準線で `gpu.devices` が 1、作り直しの後のゴールデンが前と同じ、modeset が 0(FakeKms)。`in_flight`、presenter、completion の待ちが 1 フレーム以内に空く。L2 の組み合わせ(4.2)を通る。ネストの e2e で 10 回注入して foot と gtk4-demo が生きている。60 秒に 3 回のロスト、作り直しの失敗、作り直しから 10 秒フリップがないときは、今と同じ終了コード 1 で終わる(L0 と L2)。旗(`--debug-allow-gpu-lost`)のない kokeWM は注入を断る(L2)。実機(S7a)で 5 回注入し、出力ごとの黒い時間を記録する(目安 1 秒未満)。繰り返しが守りに当たらない形は 3 の 7。(2026-10-09、Z2 の最初の波: 旗のない kokeWM が注入を断ること(L2)と、守りの L0 だけを満たした。作り直しの実体がまだないので、ロストは注入でも本物でも終了コード 1 で終わる。残りは Z2 の作り直しの波。5 章の Z2)(2026-10-09、Z2 の作り直しの波: S7a のほかを満たした。L2 の 100 回(B10)と L3 の 100 回(B12。窓と一度しか commit しない layer の surface を描いたまま、毎回 `gpu.devices` 1、surface ごとの Smithay の文脈の数 1、台帳と `fd.sync_file` が基準線、終わりに modeset 0、ゴールデンがロストの前と同じ、validation 0)。組み合わせは Q1 で L3 の GPU の台へ移した(B14。pause、resume の直後、hotplug、出力の適用、HDR on。ポリシーのホストの再起動は書いていない(TTY の GPU の台はサービスを起こさない)。サービスの再起動とロストの重なりは、IME の再起動の e2e `nested_device_lost_during_an_ime_restart` が見る)。ネストの e2e `nested_device_lost`(foot、gtk4-demo、swaybg を出したまま 10 回)。守り、作り直しの失敗、10 秒の見張りの終了コード 1 は L0、L2 と L3 の B15、旗のない拒否は L2 と e2e の C3。古いデバイスの点の待ちは作り直しの後の最初のフリップで空く(B13)が、クライアントへの開放は Q3 で狭めた: 作り直しが落とすのは kokeWM の保持だけで、今のクライアントのバッファは release しない(ADR-021 決定 7。B7a、B7b、B16)。ドライバの報告したロストは、S7 が受け入れるまで今までどおり終了コード 1(`RealLoss::Exit`。Q6、7.2)。(2026-12-10 の注: S7 なしで既定を `Rebuild` にした。J-12539)残りは S7a(s7a-lost の実行と tty_report の黒い時間は入った)。5 章の Z2)
3. **パスごとの GPU の時刻**: どのフレームもパス(シーン、backdrop、encode)ごとの GPU の時間を stats と新しい `kokectl debug frames` に出す。キャプチャの encode の時刻は C2 で足す。`tty_report` は今、描き始めが遅れた取りこぼし(クライアントの遅れ)を除いて数える(m2-plan 15.9)。これに、3 の 52 の分け方(late-commit と合成器のせい)で数を足す。時刻を取る費用は測って記録する。(2026-10-09、Z3: 満たした。キャプチャの encode の時刻は C2。koke-gpu の timestamp の query(デバイスごとに pool 1 つ、submit のスロットごとに範囲、待たずに読む)、koke-render の `FrameTimes`(upload、scene、backdrop、encode)、stats の `gpu_*` と TTY の `t_damage`、`kokectl debug frames`(出力ごとの p50/p99/最大と最新 5 フレーム)、tty_report の `misses`(3 の 52 の分け方。head ごとの note)。費用は 4K のフレーム(印 5 つ、validation なし、debug のビルド、3 回)で finish から fence まで +10–24 µs(フレーム約 1.45 ms の約 1 %)、CPU の記録は誤差の内。5 章の Z3)
4. **shm**: DP-2 の 4K の全面の shm の上げのフレームの p99 が、今の 5–6 ms の半分以下(`#[ignore]` の計測と、S7a の s7a-baseline の shm の負荷)。(2026-10-09、Z4: `#[ignore]` の計測の分を満たした。`measure_shm_upload_4k`(3840x2160 の ARGB8888、test のビルド、validation なし)で、全面の import(CPU)と完了までが 14.80/19.93 ms から 6.68/7.34 ms に、下の 4 分の 1 は 3.47/5.20 ms から 1.67/2.09 ms に。ビルドが違うので「今の 5–6 ms」とは直に比べない。DP-2 の p99 は S7a の s7a-baseline で読む(7.1)。5 章の Z4)
5. **時間**: ADR-006 を書く(2026-10-09: 草案を書いた。Z5)。`FrameClock` の目標の提示時刻と suspend の clamp の実装は M3 の Z5b(2.2 の 12)。
6. **設計**: ADR-010 の草案、ADR-021、契約 v2 の設計(ADR-022 の草案と、同じパッケージに足す `.proto` の案。handshake の実装は M3 の Z7b)、X5 の判定(Mutter の定義の出どころを含む)、X4 の記録(`docs/research/evidence/m3-x4/`)、ADR-001 と ADR-007 の追記、ライセンスと adapter の依存と unsafe の場所の検査が `check-deps.sh` にある、zbus、async-channel、pipewire、png、sha2 が解ける。(2026-10-09 の波 1 で済んだもの: ADR-010 と ADR-022 の草案、`.proto` の案、ADR-001、ADR-007、ADR-014 の追記、`check-deps.sh` の検査、オフラインの解決。X4 の記録は Z9 で済み。ADR-021 の草案は 2026-10-09 の波 1b(Z2 の最初の波)で書いた(CP-M3-0 で確定。12.1 の 1。2026-10-10 に確定した。作り直しの波の分は書いてあり、印【作り直しの波】がつく)。残りは X5 の判定)(2026-10-09、波 2 の Z8: X5 の判定を書いた(2.4、3 の 14、`docs/research/evidence/m3-x5/`)。Mutter の定義は本物の mutter 50.5 の introspection で読み、取得は要らない(ADR-001 の追記 M3-0 の 3)。これで満たした)
7. **置き場と出自**: `app::dirs`(設定、状態、キャッシュ、データ、lib、実行時の場所の唯一の決め手。`--state-dir`、`--cache-dir`、`--data-dir`、`--lib-dir`)、JSON と生成物 2 つ(`Policy.g.cs` と `crates/koke-policy/src/wire/kokewm.policy.v1.rs`)を覆う REUSE.toml、SPDX の欠けで落ちる検査(`docs/research/evidence/` のスパイクのコードは範囲の外。ADR-001 の追記)。COPYING と C#、GLSL の SPDX は M2 を閉じる作業で済み。(2026-10-09、Z10: 満たした。`app::dirs` と 4 つの置き場の引数、木の根の `REUSE.toml`、`scripts/check-spdx.sh`(`check.sh` が回す)。`third_party/` は見ない(ADR-001 の照合の追記の 3。波 1b の統合で受け入れた))
8. **試験と運用**: e2e の煙と全部の 2 段、試験ごとの専用のバス(session と system)と最小の PipeWire の枠(本物のアドレスを断る)、`desktop-fingerprint.sh` の新しい事実、`target/locks/no-gpu` の門、ディスクの空きが下限(60 GB)より上。(2026-10-09、Z12: ディスクの空きのほかは満たした。`check-gpu.sh --tier smoke|full`、testkit の `daemons` と `addresses`、fingerprint の画面共有の名前と PipeWire と portal、`no-gpu` の門と 2 秒の fence の待ち。ディスクは Z13)
9. **S7a** を通る(7.1)。合成器のせいの取りこぼしが出たら Z15 で直すか、決めること 12 の (b) に替える。(2026-10-09、Z14: S7a で読む表は tty_report に入った(7.1 の「s7a-baseline の読み方」)。tty-run.sh の s7a-baseline の実行と tty_report の s7a-baseline の期待はまだで、S7a の準備で s7a-lost と同じ形で足す)(2026-10-09、S7a の準備: 足した。s7a-baseline の報告は、全部の head の kokeWM の取りこぼし(CPU と GPU)が 0 であることを条件にする(7.1 の「S7a の準備」))

### 2.2 M3 の完了条件(設計書 §8 を測れる形に)

1. **OBS の 4K@60**: xdp-gnome の経路の OBS の PipeWire の画面キャプチャで、DP-2(3840x2160、144 Hz の SDR)を 60 fps で 10 分。キャプチャの `missed_frames` が 0、合成器のせいの seq の抜けが 0、**全部の出力で合成器のせいの取りこぼし(vblank)が 0**(3 の 52 の分け方。late-commit は数えて記録するが条件にしない。許容差は決めること 12。調査 A risks 5)。
   - 自動: 専用の PipeWire の読み手で 4K@60 を 10 分、seq の抜けが 0(全部の段の e2e の `nested_mutter_screencast_4k60`。R2 の後は headless のバックエンドの `headless_capture` でも)。実機: S7。
2. **Chromium の WebRTC**: 手元の試験のページ(`getDisplayMedia`)で、画面の共有と窓の共有が動く。窓は別の workspace に隠れていても(キャプチャの時計で frame callback に答える。3 の 12)、DP-2(1.5)と DP-4(1.0)をまたいで動かしても、大きさを交渉し直さずに流れる。
3. **restore token**: OBS のソースが、OBS の再起動と kokeWM の再起動の後に、ダイアログなしでつながる(e2e で各 3 回、S7 で各 1 回)。kokeWM の再起動を動いている xdp-gnome が越えるかは X5 で確かめ、越えなければ P7 の起動し直しの順に xdp-gnome を入れる。(2026-10-09、X5: 越えない。xdp-gnome は ServiceChannel の接続が閉じると終わり、次の呼び出しで起き直るが、xdg-desktop-portal 1.22.1 は起き直った backend の ScreenCast の性質を読み直さず、SelectSources が「Unavailable cursor mode 2」で落ちる。P7 の順には xdg-desktop-portal も入れる。両方を起動し直すと restore token はダイアログなしで通った。restore data はモニタを DisplayConfig の vendor、product、serial で照らす)DisplayConfig が EDID の安定した ID を返す(設計書 §6.4)。
4. **grim**: `grim -o DP-2` と、設定のバインドから起動した `grim -T <id>`(ID は `kokectl debug toplevels`)が正しい PNG を作る(shm へは GPU からの非同期の読み戻し。e2e はゴールデン、実機は S7)。スクリーンショットの portal(Shell.Screenshot)が動く。
5. **カーソル**: メタデータのキャプチャにカーソルが二重に写らない。埋め込みでは写る。画面のカーソルの画素は M2 と同じ(L3 のゴールデン、SDR と HDR で ±1 コード)。
6. **HDR の出力**: HDR の DP-2 を取ると clip した SDR が流れ、失敗しない。理由を 1 回 WARN し、数を `hdr_clipped` に数える。
7. **特権**: キャプチャと toplevel の一覧の global は普通のクライアントに見え、security-context のクライアントに見えない(R4 の L2)。Mutter 互換の D-Bus の面は portal の backend の外に答えない(L2。3 の 46)。
8. **ホットリロード**: セッションのソースのディレクトリで正しい変更を保存すると、ホストを起動し直さずに効く(保存から効くまで、debounce の後 100 ms 以内。X4 では 20–30 ms)。コンパイルの誤りでは前の世代が動き続け、ログと状態のファイルに出る(通知は設定したときだけ)。投げる、止まる、`Environment.Exit(0)`、stack overflow の見本のポリシーで、どれも GiveUp(20 秒に 5 回)に届かずに last-good か内蔵の既定に戻る。終了コード 75 の起動し直し(メモリの上限)は GiveUp に近づかない(xunit と e2e)。
9. **持ち越し**: xdg-foreign v1、headless のバックエンド、logind の delay inhibitor、security-context、wtype の keymap を作るか、削る順(2.4)で削ったと記録する。
10. **資源**: キャプチャの開始と停止を L2 で 1000 回、L3 で 100 回。キャプチャ中のロストを L2 で 100 回、L3 で 10 回。台帳が基準線で、止めた後のプールのバイトが 0、ストリームはロストの後も続く。
11. ADR と文書(10 章)。
12. **M3-0 から回した実装**: `FrameClock` の目標の提示時刻と suspend の clamp(Z5b。L0)、版の範囲の handshake(Z7b。v1 のホストが通る)。

### 2.3 段階ごとの関門

| 段階 | 使えること | 確かめ方 |
|---|---|---|
| M3-0 | 上がった Smithay、ロストから戻る(古いデバイスが残らない、KMS が残る)、パスごとの時刻と取りこぼしの分け方、速い shm の上げ | L2 / L3 の 100 回、e2e、S7a |
| C キャプチャの芯 | grim と ext-image-copy-capture の試験のクライアントで出力と窓を取る。カーソルがシーンの外(タイル)。隠れた窓も interval で流れる | L3 のゴールデン、e2e |
| P1 xdpw の暫定 | OBS と Chromium が xdpw 経由で取れる(Wayfire と同じ経路) | e2e(専用の PipeWire と xdpw) |
| P Mutter 互換 | xdp-gnome 50 の ScreenCast、Screenshot、restore token | e2e(専用のバスの xdp-gnome)、S7 |
| H ホットリロード | ソースを保存すると効く。壊れたソースで落ちない | xunit、e2e、U5(任意) |

### 2.4 止める点と削る順

- **X5(xdp-gnome 50)**: 専用のバスで ScreenCast のセッションが始まらない、または公開されていない面が要ると分かったら聞く。案: M3 は xdpw の経路で完了とし、Mutter の経路を M4 の前に回す。X5 の後に xdg-desktop-portal、xdp-gnome、pipewire、wireplumber、mesa の版が変わったら、契約の e2e を先に回し、落ちたら P を止めて聞く(決めること 10)。(2026-10-09、Z8: 当たらない。専用のバスで、偽の Mutter と headless の mutter 50.5 の両方で ScreenCast のセッションが始まり(Start が streams と restore token を、OpenPipeWireRemote が fd を返し、token の 2 回目はダイアログなし)、要る面は 4.4 の計画の面だけ。試した版は xdg-desktop-portal 1.22.1、xdp-gnome 50.0、mutter 50.5、gnome-shell 50.5、pipewire 1.6.9。契約の e2e は全部の段の `fixture_xdp_gnome_contract`。条件 3 つは 3 の 14)
- **X4(Roslyn)**: コンパイルの間の 50 ms の期限の外れが 1 % を超えるなら、コンパイルを短命の子プロセスに出す(ホストの GC と分ける)。X4 では 0 %(33,014 回の標本で 50 ms を超えたものは 0、最大 17 ms。本物のホストの中で確かめ直す)。参照の組を Basic.Reference.Assemblies に替えるなら、決定 3 の外なので聞く。
- **Smithay の上げ**: IME の e2e が壊れる、または合わせが Z1 の上限(0.75 週)か暦 1 日を超えたら聞く。案: M3 は 928d4a9 のまま、Z2 をその上で先に作り、M4 の始めに上げる。
- **デバイスロスト**: 作り直しで台帳が戻らない(`gpu.devices` が 1 に戻らない)、または ANV がプロセスの作り直しを求めると分かったら聞く。戻り道: 作り直しを諦め、検出、ログ、守り、台帳、注入の入口だけを入れて、今の終了コード 1 のまま M3 へ進む(キャプチャは Z2 に依らない)。決定 4 の前提はそろわないと記録する。(2026-10-09: この戻り道はまだ選んでいない。Z2 の最初の波は、ロストを検出したら守りを 1 回たたいて台帳をログに出し、今までどおり終了コード 1 で終わるが、これは作り直しの波までの途中の段で、戻り道ではない。戻り道のきっかけ(台帳が 1 に戻らない、ANV がプロセスの作り直しを求める)は、作り直しがまだないので起きていない。Z2 は次の波で作り直しを続ける。ADR-021 のステータスと結果)(2026-10-09、Z2 の作り直しの波: 作り直しが入り、戻り道のきっかけは起きていない。L3 の 100 回(A3、B12)で `gpu.devices` は毎回 1 に戻り、Z2-R0 の i915 の読みではプロセスごとの ban はない(wedge を除く。ANV の半分は mesa の源を読むまで開いている)。戻り道は選ばない)
- **基準線**: S7a で合成器のせいの取りこぼし(3 の 52)が 0 でないなら、Z15 で直す。止めるのは C2 以降だけ。0.5 週で直らなければ聞く。案: 2.2 の 1 を「キャプチャの有無で合成器のせいの取りこぼしが増えない(S7a の数を上限に)」に替える(決めること 12 の (b))。
- **Codex**: M2 の Codex の見直しが 10-13 までに終わらない、または上限に当たったら聞く(決めること 11)。案: `m3` を `m2` の HEAD から切って M3-0 の波 1 を始め、main へのマージは見直しが済んでから順に。
- **ディスク**: 空きが 60 GB を切ったら新しい作業者を始めない。40 GB を切ったら、すべてのビルドと試験を止めて整理する(btrfs の metadata の ENOSPC がユーザーのアプリに及ぶ前に)。
- **期限**: 暦で M3-0 が 3 日、M3 が 9 日(S7 を除く)を超えたら知らせる。
- **安全**: `desktop-fingerprint.sh` の前後で差が出たら、その場で止める。
- **削る順**(先に削るものから): R5 wtype の keymap → R1 xdg-foreign v1 → R3 logind の delay inhibitor → P6a Shell.Screenshot(スクリーンショットは xdpw のまま。P6b の ScreenSaver は削らない)→ R4 security-context(削ったら 2.2 の 7 は満たせず、sandbox のクライアントにもキャプチャの global が見える。今は flatpak のアプリがないので実害はないと記録する)→ K2 の IDE 用の雛形 → H1 の SDK の型の切り離し(削れば K2 の雛形は Wire.V1 の型のまま出し、壊す変更は deprecated で避ける。3 の 50)→ R2 headless のバックエンド(e2e は sway のネストで)→ C4 の印の値(INFO とログは残す)→ H5 の通知(既定は切)。キャプチャの芯、xdp-gnome の ScreenCast と restore token、ホットリロードの芯、試験の隔離(3 の 47–48)は削らない。

## 3. この計画で裁定したこと

各項は 1 行の決定と理由。詳しい形は 4 章。

**準備と土台**
1. **Smithay の上げを M3-0 の最初のコミットにする**(upstream を写し直して patch を当て直し、上げだけのコミット。取得のネットは決めること 1)。キャプチャを image-copy の duplicate_frame の変更の上に作り、キーボードの順の変更を IME の e2e で先に確かめるため(調査 A risks 2)。決定 2 の「最初」は、上げだけのコミット Z1(0.5–0.75 週)の直後に読む。理由: Z2 は Smithay と vk_smithay の import のキャッシュ(`ContextId`)と出力のアダプタに触るので、上げの前に作ると当て直しになる。上げが止める点(2.4)に当たったら、Z2 を 928d4a9 の上で先に作る。この順は決めること 1 で確かめる。
2. **週次のカナリアはやめ、マイルストーンの始めごとに上げる**。CI がなく、取得のたびにネットが要るので、週次は守れない。ADR-002 の決定 2 は、M3-0 の Z1 で書く新しい ADR(ADR-025。2026-10-09 に草案を書いた)で置き換える(ユーザーの決定、2026-10-09。決定を変えるのは新しい ADR という README の規則のとおり。前は「追記で改める」と書いていた。ADR-002 の追記)(決定 3 の `sim1222/smithay` の書き方は、M2 の F4 の追記ですでに `third_party/smithay/` の写しに直してある)。
3. **パスごとの GPU の時刻と shm の staging への写しを M3-0 に前倒しする**。キャプチャとブラーの費用を分けて測れないと、「取りこぼし 0」を判定できないため(調査 A risks 5)。M3-0 で測るパスはシーン、backdrop、encode。キャプチャの encode の時刻は C2 で足す。
4. **ディスクは M3-0 の初めに整理する**。U4 が終わってから、名指しの形だけを消す(`target/worker-*`、`wt-*`、`scratch-*`、`tmp-*`、`debug` の incremental)。残すもの: `target/m3-plan`、`m3-x4`、`m3-0`、`m2-u4`、`u4-runs`、`tty-runs`、`tty-sessions`、`tty-subject`、`locks`、`check-cs`、`m1a-completion-pending.md` と、他の M2 の記録(`m2-*`)。前と後の大きさを出す。下限は 2 段: 空きが 60 GB を切ったら新しい作業者を始めない、40 GB を切ったらすべてのビルドと試験を止めて整理する(2.4)。同時の作業者は 2–3 まで。

**デバイスロストからの復帰(決定 2)**
5. **ロストで終わらず、VkDevice から上を「デバイスの世代」で作り直す**。他のアプリの hang でも ANV はロストを返し、今は全クライアントが道連れになるため(1.3)。
   - 世代(A9): koke-gpu の `GpuDevice` が `DeviceEpoch` を持ち(Smithay の `ContextId` と同じ値でよい)、GPU のオブジェクトは作ったときの世代を持つ。古い世代のオブジェクトを新しいデバイスの submit に使えば、型つきの `GpuError::StaleDevice`(validation の誤りや未定義の振る舞いにしない)。持ち主は世代が変わったら自分で作り直す(キャッシュは世代をキーにする)。`app::recovery` が持つのは順だけで、持ち主の一覧は持たない(M4 のプール、ghost、M6 の文字の atlas が覚えて登録しなくてよい)。
   - 作り直すもの(持ち主ごと): VkDevice(同じ物理デバイス)、Renderer とパイプライン、新しい `ContextId`、出力ごとのシーンとダメージの履歴、backdrop と効果のキャッシュ、カーソルのタイルとテクスチャ、スキャンアウトの BO の Vulkan の import、ネストのホストのバッファ、キャプチャのオフスクリーンと `BufferRing`、PipeWire のバッファ(C2、P5)。【Z2 の作り直しの波で ADR-021 の決定 6 が置き換えた(2026-10-10、CP-M3-0 の見直しの C2-04): presenter(KMS の鎖とネストのホストのバッファ)は作り直さずに残し、作り直すのは Vulkan の側だけ】
   - 古いデバイスを確実に落とす(F1): Smithay の surface ごとの表(`RendererSurfaceState::textures`。`ContextId` がキー)は新しい buffer の commit か surface の破棄でしか消えず、消す公開の関数もない(`SU/src/backend/renderer/utils/wayland.rs:48, 240, 419, 569-589`)。新しい `ContextId` は使い回しを止めるが、古いテクスチャを落とさないので、commit しない surface(壁紙の layer、止まった窓)が古いデバイスを生かし続ける。そこで vk_smithay の `VkTexture` を弱い参照(世代つきの ID)にし、実体の `koke_render::Texture` は Renderer の表が持つ。Renderer を落とせば、Smithay の表に古い項目が残っても古いデバイスは生きない(Smithay の patch なし)。koke-gpu はロストの後の遅延の破棄(シーン、staging、スロット)を retire を待たずに行う(今は `DeviceShared::drop` だけ。`crates/koke-gpu/src/device.rs:741-757, 886-895`)。台帳に `gpu.devices`(生きている `DeviceShared` の数)を足し、作り直しの後に 1 であることを試験で見る。
   - GPU の時点(F4): `GpuPoint` は装置を持たない u64 で、多くの所が持つ(1.1)。新しいデバイスの timeline semaphore は `VkSemaphoreTypeCreateInfo::initial_value` = 古いデバイスの `last_submitted` で作り、古い点がすべて完了に見えるようにする(koke-gpu の open の 1 か所)。そうしないと、新しい timeline は 0 から始まり、古い点(数万)は何時間も完了しないか新しい点と混ざり、持っているクライアントのバッファと presentation の返事が退かない。待ちの一覧は ADR-021 に載せる。
   - 描画の状態(F1): ADR-011 決定 6 の「レンダリング状態の無効化」(`SceneHistory::invalidate`、新しい要素の Id、`reset_buffer_ages`)を全部の出力に当てる。DrmCompositor の私的なトラッカーは framebuffer-effect の backdrop を要素の Id で持つので、全面のダメージだけでは落ちない(ADR-011 決定 5、6)。
   - KMS の側は残す(R7): DrmCompositor(スキャンアウトの鎖)、GBM の BO、KMS の FB は捨てない(鎖を落とすと CRTC が消える。`core/testkit/fake_scanout.rs:30`)。捨てるのは Vulkan の import だけ。表示中の BO は次のフリップが済むまで保ち、modeset はしない。
   - クライアントのバッファ: dmabuf は今 attach されているバッファを新しい `ContextId` で次の描画で import し直す。shm は今 attach されているバッファから上げ直すので崩れない(F15。`RendererSurfaceState` が今の `Buffer` を持ち、wl_buffer は最後の写しが落ちるまで release されない。`SU/src/backend/renderer/utils/wayland.rs:101-112`)。バッファのない surface は次の commit まで描かない。xdg の窓には同じ大きさの configure を送って描き直しを促す(多くのツールキットは configure で描く。推論)。【ADR-021 の決定 7(Q2)が置き換えた(C2-04): 同じ大きさの configure は送らない(L3 の B16 が見る)】
   - 飛んでいたもの: `in_flight` が持つ `Buffer` を放し、drm-syncobj の release point を signal する(GPU はもう読まない)。出していたフレームの presentation は discarded。キャプチャのフレームは failed。【ADR-021 の決定 7(Q3)が置き換えた(C2-04): 作り直しは quiesce の後に `in_flight` の kokeWM の保持だけを落とす。今 attach 中のバッファは release せず、KMS に届いたフリップの presentation は残す(discarded は KMS に届かなかったフレームだけ)】
   - 失敗(R7): `RenderDeviceFactory::create` が失敗したとき、または作り直しから 10 秒以内に最初のフリップが出ないときは、直ちに `Stop::Fatal(DeviceLost)`(黒い画面のまま止まらない)。
   - ループの守り: 60 秒に 3 回のロストで、今と同じ `Stop::Fatal(DeviceLost)`(終了コード 1)。
6. **試用中の印は `$XDG_STATE_HOME/kokewm/trial/` に置き、有効にする前に書いて fsync し、生き延びたら消す**。M4 の重い効果を最初に有効にするときと、M4 の後の利用者のシェーダ(13.5)に使う。設計は ADR-021 に書き、実装は M4 の最初(使う所ができるとき。S8)。state の場所がないとき(4.6)は書かない(試験がユーザーの状態を汚さない)。
7. **試験は偽の注入で行う**(F7)。L2 は偽のレンダラの submit が `DeviceLost` を返す。L3、e2e、S7a は、製品のビルドにある入口 `GpuDevice::mark_lost()`(koke-gpu の `testing` でない。hang させずにロストを記録する)を app の `State::gpu_lost(Cause::Injected)` から呼ぶ。e2e と S7a の `kokectl debug gpu-lost` は、起動の旗 `--debug-allow-gpu-lost` があるときだけ受ける(今の `--debug-*` の旗と同じ扱い。`core/app/cli.rs:49-52, 85-89`)。旗のない kokeWM は `debug gpu-lost` を断る(L2)。製品のバイナリは試験の feature なしでビルドするので(`scripts/check-deps.sh:26`)、`testing` の注入は e2e と S7a に届かず、今の IPC にはデバッグの門がない(`crates/koke-ipc/src/request.rs`。`debug census` はいつも答える)ので、門のない `gpu-lost` は同じ uid のどのクライアントにもセッションを落とさせるため。守りの窓を短くする試験の設定も同じ旗に乗せる。本物の hang は自動の試験では起こさない(画面が 7.5 秒以上止まる)。S7 の任意の実行だけ(決めること 3)。繰り返しの試験は 60 秒に 3 回の守りに当たらないようにする(L2 は ManualClock で時刻を進め、e2e は旗の短い窓、S7a は tty-run.sh が 40 秒ごとに注入)。

**時間とキャプチャの設計**
8. **ADR-006 を M3-0 で書き、目標の提示時刻を koke-timing の `FrameClock` の出力にする**。M5a の予測のスケジューラが描き始めを変えても、koke-anim は目標の時刻だけを読むので変わらないため(調査 A risks 7)。suspend の後は、1 回で進める step の数に上限を付け(wobbly の 1/240 秒の格子)、アニメーションは終わりの状態に飛ばす。xdp-gnome 50 は `disable-animations` を送らないので入力に入れない。実装(`ClockActions` の目標の時刻、suspend の clamp)は CP-M3-0 と S7a の関門にせず、M3 の波 3 の Z5b で行う(遅くとも M4 の始め。S8)。M3 にこれを読む項目はないため。
9. **ADR-010 を M3-0 で草案にし、M3 で確定する**。中身は設計書 §6.5 のまま(出力は相乗り + capture-only、窓は独立、メインスレッドで待たない、ストリームあたり 4 バッファ)に、3 の 10–13 と 4.3 を足す。
10. **カーソルを FP16 のシーンから出し、カーソルの FP16 のタイルでブレンド空間で重ねる**(F3)。共有のパイプラインのレイアウト(sampler 1 つ、push 128 B)は変えない。
    - 形: (1) シーンのカーソルの矩形をタイルに写す(TextureReplace)。(2) カーソルの要素(テーマの絵、クライアントの surface の木。ADR-009 の M2 の追記 1)を今の texture のパイプラインで source-over する(ブレンド空間)。(3) encode は、その矩形だけをタイルから読む変種(push の dst と uv にオフセット)にする。
    - DrmCompositor には、描かずにダメージだけを出すカーソルの要素を渡す。ダメージのないフレームは描かれず(`SU/src/backend/renderer/damage/mod.rs:365-367`)、Smithay のトラッカーはその矩形のシーンを描き直すので、シーンの再描画は今と同じくカーソルの矩形だけになる(第 0 版の「カーソルだけの更新はシーンを描き直さない」は成り立たない)。
    - 理由: HDR でも正しく重なる(ADR-009 決定 1。encode の後のコード値の空間で重ねるのは ADR-009 の実験で外れた)、キャプチャのメタデータのモードに写らない(キャプチャの encode はタイルを読まない)、M5a のカーソルプレーン(載せればタイルを使わない)と M6 のデコレーションカーソルが同じ道を使う。
    - 採らない案: encode でシーンとカーソルの 2 つを読む(sampler を 2 つにする)。ADR-014、`spirv_iface`、contract の試験(`shaders/contract/binding1.frag` は今わざと断る見本)を改めることになるため。
    - ブラーの backdrop をカーソルの動きで取り直さないことは M4 で確かめる。決めるのは M3 の最初の C0 で、L3 のゴールデン(M2 と ±1 コード)で確かめる。ADR-009 決定 5 を閉じる。
11. **HDR の出力のキャプチャは M5b まで clip する**(断らない)。ブレンド空間では 1.0 が SDR の白なので、SDR の encode(clamp)で UI は正しく、HDR の明るい所(と BT.709 の外の色)だけが飛ぶ。費用がなく、DP-2 は今 SDR(1.3)。キャプチャの encode には、出力が HDR でも app が `OutputColor::Sdr` を渡す(= clip。A14)。M5b ではトーンマップの色(koke-color の新しい変種)を足すだけで、koke-render の API は変わらない。`hdr_clipped` は app が「出力が HDR で、キャプチャの色が Sdr」のときに数える。
12. **toplevel の外向きの一覧は `wm::export` 1 つにする**。消えない u64 の ID、題、app_id、状態(フォーカス、最小化、`hidden_by_policy`)、出力。ext-foreign-toplevel-list、Shell.Introspect.GetWindows、M6 の wlr-foreign-toplevel が同じ一覧を読む。workspace で隠れた窓も載せ、取れる(窓のキャプチャはオフスクリーンで描く)。3 つの見え方で ID と寿命がずれないため(調査 A risks 10)。
    - キャプチャ中の窓の surface の木(popup を含む)は、`CaptureScheduler` の interval で frame callback に答え、fifo と commit-timing のバリアも離す(`callback_due` の visible=false と FallbackTimer から外す。F2)。今のままでは、どの出力にも見えない surface は約 1 Hz でしか答えを受けず(`HIDDEN_CALLBACK_GAP` 995 ms。`crates/koke-timing/src/fallback.rs:12-18`、`core/app/frame_callbacks.rs:469`)、隠れた窓や最小化した窓の共有が約 1 fps になる。キャプチャを止めたら約 1 Hz に戻す。ADR-019 の追記と ADR-010 に書く。
13. **キャプチャと toplevel の一覧の global は `ClientCaps` の新しいビット(`CAPTURE`、`TOPLEVEL_LIST`)にし、`ORDINARY` に含め、security-context のクライアントには出さない**。設定のバインドや端末から起動した `grim -T` を通し、信頼の境を sandbox に置くため。同じ uid の sandbox でないクライアントは、もともと他のクライアントを読める。ServiceChannel が xdp-gnome に渡す接続には `PORTAL_DIALOG`(portal のダイアログを他の窓の上に出し、xdg-foreign で親を付ける)のビットを足す(A8)。D-Bus の面の境は 3 の 46。(a) では M6 まで画面に「キャプチャ中」の印がなく、portal を通さないクライアントはダイアログなしで画面と題を取れる(R12)。M3 の代わりは C4(開始と終わりの INFO、`kokectl debug capture`、任意の印の値)。ADR-020 の追記にする(決めること 5)。

**ポータル**
14. **xdp-gnome 50 は、まず専用のバスの上で X5 のスパイクにかける**。偽の Mutter のサービス(python-dbus / python-gobject で書く。入っているので zbus の解決を待たない。S4)に対して、呼ぶ名前、メソッド、性質、順を記録し、ServiceChannel なしの振る舞いと、interactive な Screenshot の要求でのアプリの振る舞いも見る。記録は e2e の契約の試験にし、xdp-gnome の更新で振る舞いが変われば大きく落ちるようにする(調査 A risks 3)。
    - Mutter の定義の出どころ(F9): Arch の mutter は D-Bus の XML を入れない(1.3)ので、入っている mutter 50.5 を Sandbox(専用の runtime のディレクトリとバス)の中で `mutter --headless --wayland --no-x11 --virtual-monitor 1920x1080` で起こし、`gdbus introspect` で ScreenCast、DisplayConfig、ServiceChannel の形を読む(写さずに zbus で書き直す。ADR-001 の 4)。同じ構成で、xdp-gnome を本物の mutter に当てた呼び出しを記録し、偽の Mutter との契約の試験の正解にする。kokeWM のセッションの外で、fingerprint を前後に。だめなら、決めること 1 のネットの 1 回に mutter の `data/dbus-interfaces/*.xml` の取得を入れる。
    - GNOME の helper(R10): 専用のバス(Sandbox の HOME と XDG はそのまま)を `<standard_session_servicedirs/>` を持つ設定でもう 1 回起こし、`NameOwnerChanged` を記録して、どの名前が自動で起きるか(gjs の org.gnome.ScreenSaver、org.gnome.Shell.Screencast)を見る。終わりにそのバスで起きたプロセスを止める。
    - kokeWM を終えて名前が消え、起動し直して名前を取り直したとき、動いている xdp-gnome が越えるかを見る。越えなければ、P7 の起動し直しの順に xdp-gnome を入れ、手順書にも書く(2.2 の 3)。
    - (2026-10-09、Z8 で済み。`docs/research/evidence/m3-x5/README.md`)ScreenCast は専用のバスで始まり、公開されていない面は要らない(2.4)。条件は 3 つで、どれも kokeWM の側で満たせる: 活性化の環境に `XDG_SESSION_TYPE=wayland`(ないと xdp-gnome は ScreenCast、Screenshot、Access を出さない。P7)、Access を gnome に振らない(3 の 16)、kokeWM の再起動では xdg-desktop-portal も起動し直す(2.2 の 3、P7)。ServiceChannel なしでは WARN を出して `WAYLAND_DISPLAY` でダイアログを開き、ScreenCast は通る。xdp-gnome は起動の 1 回だけ `OpenWaylandServiceConnection(u 1)` を呼ぶ。interactive な Screenshot に NotSupported か取り消しを答えると、アプリは応答 2 と空の結果を受け、xdp-gnome に戻り道のダイアログはない。標準のサービスのディレクトリ(FUSE を張る Documents と gvfs を除いて Sandbox に写した)でも `org.gnome.ScreenSaver` と `org.gnome.Shell.Screencast` はだれも求めず、xdp-gnome は gnome-control-center の GlobalShortcutsProvider と at-spi を起こす。Mutter の定義は mutter 50.5 の introspection で読んだ(`--virtual-monitor` は 1920x1080 でなく 1280x720。記録した面は変わらない)。xdg-permission-store は xdg-desktop-portal が使い(表 `screencast` と `screenshot`)、xdp-gnome は呼ばない。
15. **xdpw 0.8.4 を、ScreenCast と Screenshot の暫定の経路にする**(P1。ext-image-copy-capture の上で、zbus も PipeWire の producer も要らない)。Wayfire で使い慣れた経路で、xdp-gnome が崩れたときの戻り道にもなる。§6.4 の「xdpw は採らない」は最後の形の話で、Mutter 互換の経路(§0 の決定)ができたら portals.conf で切り替える。xdpw の restore token と 4K@60 は未検証。
16. **portals.conf で明示に振り分ける**。キーはインターフェースの全部の名前で書く(`org.freedesktop.impl.portal.ScreenCast=wlr`。WF の `Wayfire:wlroots-portals.conf` と同じ。F15)。見本は 2 つ: xdpw 用の `data/kokewm-portals-wlr.conf`(`default=kde`、ScreenCast と Screenshot を wlr。P1)と、最後の `data/kokewm-portals.conf`(`org.freedesktop.impl.portal.ScreenCast=gnome`、`org.freedesktop.impl.portal.Screenshot=gnome`、他は kde。P7)。ユーザーの `~/.config/xdg-desktop-portal/kokewm-portals.conf` はユーザーが手順書のコマンドで写す(エージェントは書かない。決めること 7)。`UseIn=gnome` は当てにしない。Access は gnome に振らない: xdp-gnome 50 の AccessDialog は自分で描かず `org.gnome.Shell` に回すので、gnome に振ると許可のない非 interactive の Screenshot が失敗する。`default=kde` の見本はこれを満たす(Access は kde)。(2026-10-09 の X5 の結果。2026-10-10 に CP-M3-0 で確定した。12.1 の 5)
17. **zbus は専用のスレッドで、既定の async-io で動かす。tokio は入れない**。koke-dbus は面ごとのトレイト(`MutterBackend`。4.4)を出し、問いは型つきのメソッドで、答えは async の 1 回きりの受け手(async-channel の bounded(1))で期限つきに待つ。std の mpsc を zbus の executor で待つと、他の D-Bus の呼び出しとシグナルが期限の間止まるため(A8、F14)。メインは D-Bus を待たない。
    - 名前は `DO_NOT_QUEUE` で求め、取れなければ WARN を出してその面だけを出さない(致命にしない。L0。R10)。取り終えたら `DbusEvent::Ready` を送り、app はそれ(か期限)まで autostart と portal の起動を待たせる(§6.4 の起動順。メインは待たない)。
    - どの面を出すかは app の設定で決める(TTY では既定で出す、ネストでは既定で出さない。削った面は出さない)。バスのアドレスは app が明示に渡す(3 の 47)。
18. **PipeWire のループはメインの calloop に fd で入れる(スレッドを足さない)**。バッファは kokeWM の Vulkan の画像(`!Send`)で、encode もメインで行うため。DONT_FIXATE、修飾子は 4_TILED と LINEAR を CCS より先、memfd の shm に落ちる道、どの道かをログに出す(§6.5 の規則 4)。
    - koke-pipewire の unsafe(A1、F5): add_buffer で spa_data に DmaBuf / MemFd の fd、mapoffset、maxsize、chunk の offset と stride を書き、queue の前に meta の header(seq)、damage、cursor を書く。pipewire-rs 0.10 は add_buffer に生の `*mut pw_sys::pw_buffer` を渡し、libspa の `Data` は型と fd の setter を持たず、`Buffer::find_meta` は `&T` しか返さないので、safe な Rust では書けない。これを 1 つのモジュール `spa_fill` に閉じ、外への API は安全な `VideoStream::attach(BufferId, BufferPlanes)` にする。不変条件(fd は remove_buffer まで生き、ストリームより長くは持たない)は ADR-014 の追記に書く。
    - memfd だけにして unsafe を避ける案は、§6.5 の規則 4(DMA-BUF を先に)と合わないので採らない。
19. **DisplayConfig の `ApplyMonitorsConfig` は M3 では断る**(読むだけ)。出力の構成の持ち主は `DesiredOutputs` と kokectl で、外からの構成は M6 で決める(13.4)。

**契約 v2(設計は M3-0 で 1 回。実装は使うマイルストーン)**
20. **版は機能の段にし、範囲で選ぶ。パッケージは `kokewm.policy.v1` のまま足し算で育てる**(A2、F13)。
    - 新しいフィールドと oneof の枝を同じパッケージに足す。`v2/` の別パッケージは作らない。別のパッケージは C# の名前空間 `Koke.Policy.Wire.V2` を生み、SDK の公開の型(Wire.V1 の生成の型でできている)と利用者のソースが壊れ、最初のフレームを版を知る前に解けないため。
    - 版の番号は段: 1 = 今、2 = M4 の段(WorldDelta、アニメーション、群、スナップ、宣言の Reset)、3 = M6 の段(UI の木、Toplevel、カーソル)。1 つの「2」では M4 と M6 の kokeWM を見分けられず、kokeWM は解けない FromPolicy を丸ごと捨てる(`core/app/policy/remote/channel.rs:111-117`)ため。
    - handshake の形を凍結する: `Hello { protocol_version = 1(話せる最大), host_name = 2, min_version = 3(ないときは protocol_version と同じ) }`、`Welcome { protocol_version = 1(選んだ版) }`。field 1 を残すので、v1 のホストはそのまま通る。今は kokeWM も C# のホストも field 1 の完全一致を見る(`crates/koke-policy/src/session.rs:147`、`policy/Koke.Policy.Host/PolicySession.cs:38-40`)。
    - 範囲は両側で持つ。現実の版ずれは「走っている古い kokeWM の下で、パッケージの更新の後に起動し直された新しいホスト」(Supervisor、終了コード 75、`kokectl policy restart` が `/usr/lib/kokewm/policy` の新しい DLL を起こす)なので、ホストも前の版を受ける。
    - 壊す変更(丸ごとの World の再送をやめる、`World.pointer` をやめる)は版で切り替え、スキーマからは消さず deprecated の印を付ける(生成の型に残り、利用者のソースが壊れない)。v1 のホストは M4 の終わりまで受ける。
    - 実装(Rust と C# の handshake、C# の Welcome の完全一致の検査の改め)は Z7b で、M3 の波 3 に置く(遅くとも M4 の始め。S8)。
21. **World は差分にし、ポインタを World から出す**: Welcome と再同期の求めのときだけ全部を送り、他は `WorldDelta`(窓の追加、変化、削除、出力、重なり、フォーカス、窓の群と出力ごとの今の群。serial つき)。ポインタは要る要求(Manage、Binding)と事象(InteractiveStarted)にだけ付ける。今はほぼどのポインタの動きでも次の事象が World を丸ごと運ぶため(調査 A risks 8 の直し)。SDK が WorldDelta を当てて丸ごとの World を `IPolicy` に渡す(3 の 49)。M4 で実装。
22. **アニメーションと効果の宣言**: `AnimationSpec { effect: 組み込みの列挙, duration_ms: 上限でクランプ, curve: Spring | Bezier | Lut(64 点まで) }`。開くは `ManageReply` のフィールド、閉じるは前もって宣言した規則の表(`SetAnimationRules`。app_id、役割、種類 → 効果)だけで Rust が決める(surface が消えてから往復できないため)。最小化、workspace の切り替え、配置は命令の任意の `transition`。指定が変わったら値と速度を保って retarget。M4 で実装。
23. **UI の木の差分**: 宣言の組の Reset(3 の 49)の後に木を丸ごと宣言し直せる(ホットリロードとホストの再起動の後)。ノードに役割(Close、Maximize、Minimize、Move、ResizeEdge(辺)、Title、Custom(id))を持たせ、役割のノードは C# なしで Rust が実行する。C# に返すのは Custom の事象だけ。ホストが戻るまで最後の木を保ち、GiveUp で組み込みの木。insets が変わる差分は 1 つのトランザクションで全部の窓を configure し直す。M6 で実装。
24. **workspace の群は合成器に見え、持ち主はポリシー**: `DeclareGroups`、`SetGroup(window, group)`、`ActivateGroup(output, group, transition)`。kokeWM は所属と出力ごとの今の群を知り(vswitch、cube、expo を描き、ext-workspace を出すため)、決めるのはポリシー。FloatingPolicy に落ちている間は群をそのままにし、群の切り替えだけを Rust の組み込みの動作として受ける。今の `SetVisible` と札の方式は v1 のホストのために残す。M4 で実装、ext-workspace は M6。
25. **toplevel の要求**: タスクバーからの activate、close、最小化、最大化、fullscreen、`set_rectangle` を `Request::Toplevel { window: PolicyWindowId, action }` にし、activation と同じ決定点(期限と FloatingPolicy の代わりの答え)を通す。ID は契約の `PolicyWindowId` で、`wm::export` の `ExportId` から `WindowId` への写像は app に置く(内部の型は契約に出さない。ADR-007 の M2 の追記 1。A17)。M6 で実装。
26. **スナップの区域の宣言**: `DeclareSnapZones(Vec<SnapZone { 出力の選び方, きっかけの領域(使える領域からの論理 px), 結果: Maximize | Rect(使える領域の割合) }>)`。毎フレームの予告と落としは Rust が続けて行い、既定の区域は今の上の縁の最大化。M4 で実装(13.1 の WF の move のスナップ)。
27. **デコレーションカーソルの宣言**: `DeclareCursor { id, 画像のハッシュか UI の小さな木, hotspot }` と、それを使う範囲(全体、窓、UI のノードの hover)と形(置き換え、または普通のカーソルの飾り)。画像は内容のハッシュで 1 回だけ送る: `DeclareImage { hash, width, height, scale, rgba(premultiplied) }` を 1 枚ごとに 1 メッセージにし、1 MiB 未満かを SDK と kokeWM の両方で検査する(本体は 1 MiB まで、越えたら接続が切れる。`proto/kokewm/policy/v1/policy.proto:12-14`)。kokeWM は世代をまたいでハッシュで使い回し、再宣言で送り直さない(A17)。M6 で実装(13.4)。
28. **v2 の検査は v1 と同じ原則**: 未知の ID は無視、数はクランプ、NaN と無限は断る。`.proto` が唯一のスキーマ(ADR-018)のまま、同じパッケージに番号を足す互換の進化にする(3 の 20)。M3-0 は案だけ書く。

**C# のソースのホットリロード(決定 3。数は X4、`docs/research/evidence/m3-x4/`)**
29. **ホストの中の Roslyn と collectible ALC の「世代」で差し替える。ソケットとプロセスは残す**。dotnet watch はこの構成に合わない(2 回目の Hello で切られる、Supervisor が見るのは watch の pid、起動時の MSBuild が 5 秒の期限に危ない。調査 A hot-reload 1 の直し)。プロトコルの変更は要らない。§6.11 が退けたのは合成器の中の .NET で、別のプロセスのホストの中の ALC は退けていない(調査 B delivery 13 の直し)。
    - v1 の間は、世代を替えるたびに `SetBindings` を必ず送る(空でも)。前の世代のバインドが残らないため。段 2 からは `ResetDeclarations`(3 の 49)に置き換える。
    - CallbackId(uint32)を `(generation << 16) | n` に付け替える。16 ビットで回る世代を上位 16 ビットに、n は下位 16 ビット(SDK は 1 から数える。`policy/Koke.Policy.Sdk/KeyBindings.cs:34`)。n が 65535 を超える世代は読み込みの失敗にする(F15)。世代の違う Binding の要求には空の Commands を返す。差し替えの直前にソケットにあった要求が新しい世代の別の処理に当たらないため。kokeWM 側は変えない。
    - 呼び出しごとに例外を捕まえ、PDB の行をログに出して空の答えを返す。`Create` か `Connected` が投げたら読み込みの失敗として前の世代を残す。3 回続けて投げたら last-good に戻す。
    - 印(`KOKE_POLICY_STATE`。既定は `$XDG_STATE_HOME/kokewm/policy/`): 有効にする前に pending を書いて fsync し、10 秒と 1 つの要求を生き延びたら last-good に上げる。起動のたびに「実行中」の印を書き、消すのは kokeWM がストリームを閉じてプロトコルが正しく終わったとき(`ExitClosed` の道)と、呼び出しの合間に SIGTERM を受けたときだけにする(2026-10-10 に改めた。J-328、J-452、ADR-023 の追記 M3 の H5 の 8。前の文は `ExitClosed` の道だけとしたが、それではログアウト(kokeWM の終了は SIGTERM を送る)のたびに印が残り、last-good が 3 回のログアウトで隔離され、試用中のソースがログアウトで隔離された(A16 の穴)。CP-M3-1b で確かめる)。`AppDomain.ProcessExit` や finally では消さない(`Environment.Exit(0)` も ProcessExit を走らせ、印が捕まえるはずの終わり方を隠すため。F10)。起動時に、実行中の印が残ったまま 3 回終わったハッシュは隔離し、last-good か内蔵の既定で始める。pending を隔離するのは実行中の印も残っていた(正しく終わらなかった)ときだけで、正しい終わりの後の pending は last-good に上げず、次の起動でもう一度試す(10 秒の試用をやり直す。普通のログアウトの直前に保存した変更を黙って捨てないため。A16)。状態の遷移(pending → 試用 → last-good / 隔離)は ADR-023 に表で書き、xunit の表の試験にする。stack overflow、FailFast、ネイティブの落ち方のように捕まえられないものをこれで受ける。
    - kokeWM 側の変更は 2 つ(F10、A5。終了コードの約束は 4.5 の表): 0 の終了は kokeWM がストリームを閉じた後だけ正常とし、閉じていないのに 0 なら失敗として数えて起動し直す(残る 0 は利用者のコードの `Environment.Exit(0)` で、今はこれを起動し直さない。`core/app/supervisor.rs:37-45`)。75(EX_TEMPFAIL)は「起動し直してほしい」で、失敗に数えず待たずに起こす(メモリの上限と漏れた世代。下)。今のホストには起動し直しを求める道がなく、0 以外はすべて失敗に数えるため。Supervisor は汎用のまま(4.5)。
    - 止まったときの見張り: 1 つの呼び出しが 100 ms を超えたら(X4 では、コンパイルと GC がセッションに与えた遅れは最大 17 ms なので、100 ms は誤って当たらない)、見張りのスレッドが隔離の印を書いて FailFast する。kokeWM は期限(バインド 50 ms、配置と activation 100 ms。`core/app/policy.rs:65-71`)を 3 回続けて外すと切り、要求が続けば 0.15–0.3 秒で切る(推論)ので、これより下に置く。加えて SIGTERM の handler(`PosixSignalRegistration`)が印を決める: 呼び出しの最中なら印を変えず(その世代の悪い終わりとして次の起動が判定する)、合間なら正しい終わりにする。どちらも最後の印の変更で、その後の変更は無視する(kokeWM の切断と競っても印が残る)(2026-10-10 に改めた。前の文は「飛んでいる呼び出しの世代に印を書く」。J-328、J-452、ADR-023 の追記 M3 の H5 の 8)。世代の始まり(読み込みと `Create`、`Connected`)は 1 秒(`StartLimit`)で見る(2026-10-10。J-338 を改めた J-451。ADR-023 の追記 M3 の H5 の 7)。
    - コンパイルはプロトコルのループの外の専用のスレッドで、`concurrentBuild: false`(既定の true はスレッドプールを使い、セッションの続きと取り合う)。Linux では `Thread.Priority` が効かないので、`setpriority(PRIO_PROCESS, gettid())` を P/Invoke で。差し替えはメッセージを 1 つ扱い終えた合間で行い、読み手は専用のタスクがチャネルに流す(区切りの途中で読みを取り消すと区切りが壊れるため)。
    - Hello は待たせない: キャッシュの dll、last-good、内蔵の既定のどれかで直ちに送り、コンパイルは Hello の後に裏で行う。キャッシュが当たったときも、watch が有効なら Hello の後に 1 回裏でコンパイルして Roslyn を温める(X4: 冷えた最初のコンパイルは 1.8 秒で、ほとんどが Roslyn の JIT。温まった後の 1 行の変更は p50 15 ms、p95 21 ms、誤りの報告は 7–9 ms)。watch が無効なら Compiler を読まない(4.5。A13)(2026-10-10 の H5 は、キャッシュの key が Roslyn の版を要るので watch が無効でも起動で Compiler を読み、見張りと温めだけを止めた。ADR-023 の追記 M3 の H5 の外れ。J-446。CP-M3-1b で確かめる)。
    - 世代に触るコードは小さい `[MethodImpl(NoInlining)]` のメソッドに置き、古い世代が消えたかは次の差し替えのときに確かめる(X4: 長く走るメソッドの中で `AssemblyLoadContext.All` を数えると、tier-0 の JIT のコードが一時の参照を持ち続け、古い世代が次の差し替えまで残った。推論)。X4 では 1000 世代のすべてが GC 2 回のうちに回収された。
    - メモリ: Roslyn を読むとホストは約 51 MB から約 122 MB になり、コンパイルごとに少しずつ増える(500 回の後は 1 回約 25 KB。世代を残さなくても同じで、Roslyn と JIT の分)。コンパイルの回数か RSS の上限(例: 300 MB)を越えたら、終了コード 75 で終わって起動し直してもらう(失敗に数えない)。NuGet の Roslyn は ReadyToRun でなく(IL だけ、10.2 MB)、6.8 MB の各言語の資源の dll は配らない。
30. **参照の組は targeting pack**(`Microsoft.NETCore.App.Ref` の ref)。なければ実行中のランタイムの dll(TRUSTED_PLATFORM_ASSEMBLIES)に下がる。決定 3 の restore を Roslyn 1 つに保つため。X4 では、どちらでも DefaultPolicy.cs が誤りも警告もなく通り、targeting pack の方がメモリが少ない(111 MB と 180 MB)。ランタイムの dll は型の置き場が参照の組と違うことがあり脆い(Basic.Reference.Assemblies の README)ので、下がったときは 1 回 WARN を出す。Sdk、Wire、Google.Protobuf の参照は、ホストの起動時に読み込んだアセンブリのファイル(`Assembly.Location`)を読んだバイト列から `MetadataReference.CreateFromImage` で作って持ち続け、後から `/usr/lib` のファイルを読まない(A10。パッケージを更新した後も、走っているホストの型とコンパイルの参照が合う)。Basic.Reference.Assemblies は入れない(入れるなら聞く)。
31. **キャッシュは `KOKE_POLICY_CACHE` の下の `policy/<key>/`**(既定は `$XDG_CACHE_HOME/kokewm/policy/`)。key は、ソースの名前と中身の sha256、Sdk と Wire の MVID(読み込まれているアセンブリから取る)、Roslyn の版、LangVersion と定義。ディレクトリは 0700 で、読む前に所有者が自分で group と other が書けないことを確かめる。版をまたいだ MissingMethodException を避けるため。last-good は DLL でなくソースのハッシュ(とソースの写し)で状態に記録し、DLL はキャッシュから引く。key が外れたら last-good のソースをコンパイルし直す(その間は内蔵の既定。A10)。パッケージの更新の後に、古い Sdk に向けてコンパイルした last-good の DLL を読んで MissingMethodException になるのを避けるため。
32. **場所は kokeWM が環境変数で必ず渡す。誤りは 3 か所に出す**(A4、A12、R9)。
    - kokeWM は `Dirs` から `KOKE_POLICY_SOURCE`、`KOKE_POLICY_STATE`、`KOKE_POLICY_CACHE`、`KOKE_POLICY_STATUS` をホストに渡す(`ServiceLink::Channel` を広げる。`core/app/services.rs:84-87`)。`[policy] host` の上書きのときも同じで、変わるのは実行ファイルだけ。
    - ホストは場所を自分で決めない: 変数がなければ内蔵の既定だけで動き、監視も印も持たず、それを 1 回 WARN する。子の環境は `XDG_CONFIG_HOME` などを通す(`core/app/launch.rs:33-46`)ので、ホストが自分で既定を探すと、`--config-dir` の試験やセッションでもユーザーの木を読むため。e2e の `nested_policy_hot_reload` で「変数がないホストは `XDG_CONFIG_HOME` の下を読まない」を確かめる。
    - 誤りは、ログ(`path(line,col): error CSxxxx`)、状態のファイル(`$XDG_RUNTIME_DIR/kokewm-<display>/policy-status.json`。世代、ハッシュ、診断。ソケットと同じく表示ごとにし、ネストや 2 つ目のセッションが上書きしない。A12)、通知(`[policy] notify = true` のときだけ。既定は切。決めること 9)。通知は `notify-send` を切り離して起動し、2 秒で打ち切り、プロトコルのループからは待たない。本物のバスの通知はユーザーの通知のサービスに拾われ、通知のサービスの起動は呼び手を止めうるため(1.3)。
    - 試験のセッションでは既定を写さない。試験とセッションがユーザーの `~/.config/kokewm` を読み書きしないため(調査 A hot-reload の脱落)。

**スナップ**
33. **今の Rust のスナップは §0 からの逸脱として記録する**(U4 の間のユーザーの求めで作った。m2-plan 15.11)。契約 v2 で区域の宣言にし(3 の 26)、毎フレームの実行は Rust に残す。設計書 v0.5 の注と ADR-022 に書く。

**インストールの置き場(M3-0 は土台、M3 は写し、残りは後)**
34. **置き場**: バイナリは `/usr/lib/kokewm/`(`policy/` に Launcher、Host、Compiler、Sdk、Wire、Google.Protobuf、Microsoft.CodeAnalysis.dll と Microsoft.CodeAnalysis.CSharp.dll(合わせて 10.2 MB)、組み込みの既定。各言語の資源の dll は `SatelliteResourceLanguages` で外す。F14)、ソースと雛形は `/usr/share/kokewm/skel/`、ユーザーは `~/.config/kokewm/`(config.toml、outputs.toml、policy/)、キャッシュは `~/.cache/kokewm/`(0700。コンパイルしたもの)、状態は `~/.local/state/kokewm/`(印、manifest、pristine、last-good のソースの写し)。FHS の区分と「写すのは skel の中身だけ」を見て分かる形にするため。
35. **写すのはモジュール単位で、その module を使う設定のときだけ、無いときだけ**(config.toml、policy/。M4 からのものは要るときに決める)。起動の `app::run` で設定の監視を作る前に、tmp に作って `renameat2(RENAME_NOREPLACE)` で置く。ファイル単位で混ぜると版が混ざってコンパイルできなくなるため。manifest に一度写したと残っていれば、無くても写し直さず、WARN を 1 回出す(消したのはユーザーの意思。A12)。今の「新しいアカウントでは監視が始まらない」穴も一緒に塞ぐ(調査 A install 3)。
36. **更新は pacman と同じ三方比較**: 写したときの原本(pristine)とハッシュを状態に残し、触っていないファイルだけを自動で新しくし、3 つとも違えば触らず WARN と `kokectl defaults diff`。`.pacnew` のようなファイルは `~/.config` に置かない(dotfiles を汚さない)。記録は M3 の写しから残し、比べる処理は後(11 章)。
37. **config.toml の雛形は全部の行を注釈にする**。キー単位で既定に重なる今の読み方のまま、パッケージの既定の変更が届くため。
38. **データの場所はビルド時に埋め込み、引数で上書きできる**(A11)。bin の `main.rs` が `option_env!("KOKEWM_DATADIR")` と `option_env!("KOKEWM_LIBDIR")` を読み(前例は `KOKEWM_BUILD_ID`、`crates/kokewm/src/main.rs:18`)、`LaunchConfig` の `InstallLayout` として kokewm-core に渡す(kokewm-core はビルドの環境を読まない。プロセスの中の GPU の試験が並べた木を渡せる)。`--data-dir` と `--lib-dir` で上書きできる。cargo のビルドでは空で、写しは何もしない。e2e と S7 は K2 で組んだ `target/stage/usr/{share,lib}/kokewm` を引数で渡し、本物の道(skel の写し、`source = "policy"`、Launcher の既定の argv)を回す。`XDG_DATA_DIRS` は探さない。Sandbox は `XDG_DATA_DIRS` を入れないので、仕様の既定の `/usr/share` から入れたパッケージを試験が拾ってしまうため。
39. **版の印**: SDK に `[assembly: KokeSdkApi(N)]`、skel の manifest に形式の版、パッケージの版、sdk_api、ファイルごとの sha256(sha2)。sdk_api は SDK の公開の C# の API で数える(3 の 50 で Wire を SDK の内部にした後。それまでは `.proto` の互換も数える。SDK の公開の型が Wire.V1 の生成の型でできているため。調査 A install の脱落)。
40. **M3-0 に入れるのは `app::dirs`(状態、キャッシュ、データ、lib、実行時の場所と、`--state-dir`、`--cache-dir`、`--data-dir`、`--lib-dir`)と、JSON と生成物 2 つ(`Policy.g.cs` と `crates/koke-policy/src/wire/kokewm.policy.v1.rs`)を覆う REUSE.toml と、SPDX の欠けで落ちる検査だけ**(生成物 2 つは 2026-10-09 のユーザーの決定。ADR-001 の追記)。COPYING、README.md、C# と GLSL の SPDX は M2 を閉じる作業(m2-plan 15.12)で済んだ。M3 は K2(skel、写し、記録、`target/stage`)。三方比較、`kokectl defaults`、PKGBUILD、`.desktop`、`/usr/share/xdg-desktop-portal/` の portals.conf、ライセンスの表記の束は、乗り換えを決める M4 の後に回す(11 章)。

**M2 からの持ち越し**
41. **5 項目を M3 で作り、削る順(2.4)を決める**:
    - xdg-foreign v1(GTK3 のアプリの portal のダイアログの親。xdp-gnome は GTK4 で v2)。Smithay の `XdgForeignState` は v2 だけで、表は私的で `ZxdgImportedV2` に型が決まっている(`SU/src/wayland/xdg_foreign/mod.rs:38-40, 88-131`)ので、v1 の export を v2 の import から引けない(F8)。Smithay の xdg_foreign をやめ、v1 と v2 を `core/protocols/xdg_foreign.rs` に自前で書く(表は 1 つ。IM、TI、VK と同じ前例)。Smithay に表の口を足す patch 5 は、ユーザーの承認が要る(ADR-002 決定 4)ので採らない。
    - headless のバックエンド(仮想の出力をオフスクリーンに描き、時計はタイマ。キャプチャの e2e を sway なしで回す)。
    - logind の delay inhibitor(system bus。眠る前に出力を消し、フリップを片付け、任意で lock を待つ。今の `WakeDetector` は戻り道として残す)。
    - security-context(sandbox のクライアントの global を絞る。M2 の申し送りどおり、shortcuts-inhibit の global は隠せないので sandbox のクライアントの inhibitor は有効にしない)。
    - wtype の keymap(VK の keysym が seat の keymap にあれば読み替え、なければフォーカスのクライアントに一時的に VK の keymap を送る。IM の VK の道は変えない)。

**試験と運用**
42. **GPU の試験と e2e は、kokeWM のセッションの外で、門の下で回す**(決定 1、R17)。前後に `desktop-fingerprint.sh`。外で回す試験が hang すれば、同じ GPU の Wayfire とユーザーのアプリ(OBS、ブラウザ、VR)も巻き込みうるし(1.3)、重い e2e はユーザーの VR や配信のフレームを落としうるので、次の門を置く。
    - L3 の fence の待ちは 2 秒で試験を落とし、リセットを待たない。
    - 新しいシェーダ(タイル、キャプチャの encode の変種)は、先に回数に上限のある小さな L3 で 1 回通す。
    - `check-gpu.sh` は `target/locks/no-gpu` があれば始めない。このファイルはユーザーが `touch` で置ける(VR、配信、会議の間)。
    - 10 分の `nested_mutter_screencast_4k60` は S7 の前の全部の段だけ。
    - 決めたセッション(S7a、S7)の間は何も回さない(5 章の表)。
43. **e2e は煙と全部の 2 段にする**。煙は CP ごと(数分)、全部はユーザーのセッションの前。キャプチャの e2e は試験ごとに専用の PipeWire(3 の 48)とバス(3 の 47)を使う(調査 A risks 20)。
44. **新しい依存にはライセンスの検査を足す**(`cargo metadata --offline` の license を許可の表と比べる。今は辺だけを見ている)。cssparser(MPL-2.0)は taffy の任意の feature なので切り、self_cell は Apache-2.0 を選んだと記録する。M3 で足す外部の依存: zbus と async-channel(koke-dbus)、pipewire と libspa(koke-pipewire)、png(1 回きりのスクリーンショットのシンク。app)、sha2(`core/defaults` の manifest のファイルごとの sha256)。M3–M6 の依存は ADR-007 の追記に 1 回で並べる(13 章の分も。A15、F14)。
45. **Smithay の image_copy_capture の出自を ADR-001 に追記する**: cosmic-comp(GPL-3.0-only)の screencopy に基づくと書かれている。Smithay(MIT)に入れたのは元の 2 人(System76)でない作者で、元の作者は後から Smithay の中で直し、取り込んだ(2026-10-09 に Smithay の履歴で確かめた。ADR-001 の追記 M3-0 の 1。第 1 版の「System76 の作者が入れたもの(推論)」は履歴と合わない)。kokeWM は依存として使い、コードを写さない(`SU/src/wayland/image_copy_capture/mod.rs:83-85`)。あわせて ADR-001 の「Mutter の D-Bus の定義は M3 の前に確かめる」を閉じる: 定義は X5 で本物の mutter の introspection から読み(3 の 14)、メソッドの名前と型を仕様として読み、XML は写さず zbus の定義を自分で書く。

**第 1 版で足したもの**
46. **Mutter 互換の D-Bus の面は portal の backend にだけ答える**(R11)。Introspect、Screenshot、ScreenCast には、その時点で `org.freedesktop.impl.portal.desktop.gnome` を持つ unique name(試験のバスでは試験の道具)だけに答え、他には `AccessDenied` を返す(L2)。決定 5 の境は Wayland の global の話で D-Bus に届かず、そのままではバスの上のどのプロセスもダイアログなしで画面と窓の題を取れるため(GNOME Shell も送り手を絞る。推論)。Screenshot の書き先は裸のファイル名だけを受ける(`/` を含まず、`.` と `..` でない。`.png` は任意。xdp-gnome は書き先に名前だけ(`"Screenshot"`)を送る。X5): kokeWM の写真のディレクトリ(XDG のピクチャ、なければ HOME)に `NAME.png`、あれば `NAME-N.png` として `O_CREAT|O_EXCL|O_NOFOLLOW` で書き、上書きしない。絶対のパスとほかの相対のパスは断る。`$XDG_RUNTIME_DIR` は許す所に入れない(14 章の R11 の書き先の問いは、これで閉じた)。相対の名前の扱いは gnome-shell と同じ(仕様として読んだ。gnome-shell は絶対のパスも受けるが、kokeWM は断る)。L1 の tempdir の試験(K2 の試験と同じ形)。P6a で作り、ADR-024 に書く。(2026-10-09 の X5 の案を、2026-10-10 に CP-M3-0 で確定した。12.1 の 4。前の文の「相対のパスと、X5 で記録した xdp-gnome の書き先の外は断る」では、xdp-gnome が名前だけを送るのでどの Screenshot も失敗した。記録は `docs/research/evidence/m3-x5/README.md` の 3)
47. **試験と開発の実行は既定のバスと PipeWire を使わない(アドレスを明示する)**(R1)。koke-dbus と koke-pipewire は既定のアドレスを自分で探さない(zbus の `Connection::session()` / `::system()` と、PipeWire の既定の remote を使わない)。app が `DBUS_SESSION_BUS_ADDRESS`、`DBUS_SYSTEM_BUS_ADDRESS`、PipeWire の socket の明示の値を渡し、値がなければその面を出さず WARN を 1 回出す(L0)。zbus は環境がないと `$XDG_RUNTIME_DIR/bus` と `/var/run/dbus/system_bus_socket` に落ち(`zbus-5.14.0/src/address/mod.rs:64-95`)、PipeWire も `$XDG_RUNTIME_DIR/pipewire-0` に落ちるので、Sandbox の外の実行がユーザーのバスで `org.gnome.Mutter.*` を取り、ユーザーの PipeWire に node を出し、本物の logind に inhibitor を取りうるため。試験の Fixture は `/run/user/<uid>/bus`、`/run/user/<uid>/pipewire-0`、`/run/dbus/system_bus_socket` を指すアドレスを断る。`check-deps.sh` は `Connection::session` / `::system` の使用で落ちる。
48. **専用の PipeWire は最小の設定で起こす**(R2)。既定の `pipewire.conf` を使わず、testkit の最小の設定で `pipewire -c <それ>` を起こす。中身は protocol-native、client-node、adapter、link-factory、metadata、spa-node-factory だけで、module-rt、module-portal、x11-bell、jackdbus-detect は入れない。wireplumber が要るときは専用の profile だけで起こし、monitor.alsa、monitor.bluez、monitor.v4l2、monitor.libcamera、support.reserve-device を切る。既定の構成は ALSA、v4l2、libcamera、bluez の monitor を起こし、専用のバスではユーザーの PipeWire の ReserveDevice1 の予約が見えないので、ユーザーの音の装置やカメラを開きうるため。Fixture は起動の後に `/proc/<pid>/fd` を読み、`/dev/snd/*`、`/dev/video*`、`/dev/media*` を開いていたらその試験を落とす。(2026-10-09、Z12 で確かめた: 上の一覧に `module-access` も要る。ないとどのクライアントにも権限が付かず、何も見えない。6.2)
49. **宣言の寿命を 1 つの規則にする**(A6)。バインド、閉じる規則(3 の 22)、スナップの区域(3 の 26)、群の定義(3 の 24)、カーソル(3 の 27)、UI の木(3 の 23)を 1 つの「宣言の組」とする。
    - 段 2 からは `ResetDeclarations` の命令で組を組み込みの既定に戻してから宣言し直す。世代の差し替えとホストの起動し直しの両方でホストが送る(v1 の「世代を替えるたびに SetBindings を必ず送る」という暗黙の約束をこれで置き換える)。番号の generation は送らない(ホストの世代の数はプロセスごとで、起動し直しで 1 に戻るため)。kokeWM は接続と Reset の回数で数える。
    - ホストが去っている間は最後の組を保つ。GiveUp と手での退避では組み込みの既定に戻す。今のバインドの stand-in(ADR-018。ホストが決めない間、ホストの Callback のバインドが同じキーの FloatingPolicy のバインドとして働く)をこの規則のどこに置くかは ADR-022 で決める(案: 去っている間だけ stand-in、GiveUp と手での退避で既定に戻す)。
    - World と WorldDelta に窓の群と出力ごとの今の群を入れ、札に頼らない。起動し直したホストや新しい世代が群を取り戻せるため(今の C# の既定は札から workspace を取り戻す。`policy/Koke.Policy.Default/DefaultPolicy.cs:20-22`)。SDK が WorldDelta を当てて丸ごとの World を `IPolicy` に渡す(世代の差し替えで再同期が要らない)。
50. **SDK の公開 API は版をまたいで保ち、Wire は SDK の内部にする**(A2、F13)。SDK は自前の World、WindowInfo、Command などの型を持ち、Wire.V1 の生成の型を internal にして写す。H1 で `IPolicy` の形をこれに合わせてから K2 の雛形を出す。雛形が `~/.config/kokewm/policy/` に写された後は、利用者のソースが SDK の公開 API に依るため。今は SDK の 15 のファイルと DefaultPolicy.cs が `Koke.Policy.Wire.V1` を使う。
51. **ログと証拠に私的なものを残さない**(R6。ADR-020 の 11 を広げる)。`zbus` の target にも `key_cap` と同じ上限をかける(debug まで。trace の事象と span を書かない。trace ではメッセージの本体に題や token が出うる)。`wm::export`、Introspect、portal の行は ID と数だけを書く。M2 の「印の e2e」を広げ、題に印を入れた窓を作って、GetWindows と toplevel の一覧が流れた後のログに印がないことを確かめる。セッションの証拠の規則は 7.3。
52. **取りこぼしの分け方**(S1)。client の commit が vblank −(GPU のパスの推定の窓の最大 + 余裕)より後に着いたものはクライアントの遅れ(late-commit)に数える。合成器のせいは、間に合う commit があったのに CPU か GPU のパスで外したものだけ。Z3 と Z14 で `tty_report` に入れる。S5 の 426(vblank の約 1 ms 前の commit で GPU が間に合わない)のようなものは、この定義では late-commit に入る(推論。予測のスケジューラは M5a)。2.2 の 1 の許容差は決めること 12。【C2-02(2026-10-10): commit の着いた時刻は stats の `t_damage` で、commit を適用した時刻(`RedrawRequests::damage_since`)。前は TTY の反復の後処理を終えた時刻で、kokeWM の遅れが late-commit に入っていた。Z14 の基準線の数は取り直しが要る(7.1)】

## 4. モジュールの設計

### 4.1 層と依存

| crate / 場所 | 層 | 責務(一文) | 依存 |
|---|---|---|---|
| `koke-timing` | L0 | 出力ごとのフレームの時計が、描くときに目標の提示時刻も出す | koke-time |
| `koke-gpu` | L1 | + パスの境の GPU の時刻の query、デバイスの世代(`DeviceEpoch`、`StaleDevice`)、ロストの印(`mark_lost`)、ロストの後の破棄と `gpu.devices` | ash ほか(今のまま) |
| `koke-render` | L1 | + カーソルのタイル(写しと、タイルを読む encode の変種)、`EncodeTarget` の 1 つの形、パスの印 | 今のまま |
| `koke-dbus`(新) | adapter | D-Bus の面を専用のスレッドで受け持つ。`mutter`(Mutter 互換の画面共有の面)と `logind`(眠りの前後の知らせ)の 2 つのモジュールで、それぞれトレイトで境を引く | zbus、async-channel、thiserror、tracing、koke-time |
| `koke-pipewire`(新) | adapter | kokeWM のバッファとフォーマットの交渉の上に、PipeWire のビデオのストリームを出す | pipewire、libspa、thiserror、tracing |
| `core/capture`(純粋) | L2 の中 | キャプチャの期限、ダメージの履歴、バッファの輪を状態機械で持ち、使う側のトレイト `FrameSink` を定義する(源のキーと読み手の fence は型引数) | koke-time、koke-geom |
| `core/wm/export`(純粋) | L2 の中 | wm の窓を外向きの一覧(消えない ID と差分)にする | wm |
| `core/app/recovery` | app | デバイスロストを受け、止める → 放す → 作る → 世代を上げる → 無効化と全面のダメージの順を回す(持ち主の一覧は持たない) | koke-gpu、vk_smithay |
| `core/app/capture` | app | Smithay の capture の global と 3 つのシンク(PipeWire、image-copy のセッション、1 回きりのスクリーンショット)を `capture` につなぎ、源のキーを OutputId と ExportId に写す | koke-pipewire、png |
| `core/app/portal` | app | `koke-dbus` の問いに `wm::export` と出力の表から答える | koke-dbus |
| `core/app/dirs` | app | 設定、状態、キャッシュ、データ、lib、実行時の場所を起動で 1 回だけ決める唯一の所 | — |
| `core/defaults` | L2 の中 | 読むだけの木を、出自を記録しながらユーザーの木に写す | thiserror、sha2 |
| `policy/Koke.Policy.Host` | 外(C#) | ソースの世代でポリシーを動かし、壊れたら戻す(Roslyn を知らない) | Sdk、Wire |
| `policy/Koke.Policy.Compiler` | 外(C#) | ソースを世代の DLL にコンパイルし、キャッシュする | Roslyn、Sdk、Wire |
| `policy/Koke.Policy.Launcher` | 外(C#) | Host、Compiler、内蔵の既定を結ぶ薄い exe | Host、Compiler、Default |

- ADR-007 に「adapter」の区分を足す(A15):
  - 依存してよい workspace の crate は koke-time(koke-geom は要るときだけ)。外部は zbus と async-channel(koke-dbus)、pipewire と libspa(koke-pipewire)、thiserror、tracing。
  - 禁止は、L1 の禁止リスト(Smithay、Wayland、calloop、input、IPC)に ash、gpu-allocator、gbm、koke-gpu、koke-render、koke-policy、kokewm-core を足したもの(推移的に検査)。koke_gpu の形式の型は今も vk_smithay の中だけ(ADR-007 の M1a の追記 7)。
  - kokewm-core の外部の許可表には zbus と pipewire を入れない(app は adapter を通してだけ使う)。kokewm-core の app が adapter に依存し、結線する。
  - adapter は自分の領域の型(`DisplayState`、`CastRequest`、`BufferPlanes` など)を持ち、kokewm-core の型を見ない。公開のエラーは外部の型(`zbus::Error`、`pipewire::Error`)を出さず、`#[source] Box<dyn std::error::Error + Send + Sync>` で包む。
- エラーは thiserror(`RecoveryError`、`CaptureError`、`SinkError`、`DbusError`、`StreamError`、`DefaultsError`)。可視性は `pub(crate)`。adapter と L0 は `#![warn(missing_docs)]`。
- unsafe の場所を 2 つ足す(F5、A1。ADR-014 の追記、`check-deps.sh` の許可の表に各 1 か所、見本の違反(別のファイルの unsafe)で落ちることを試す。ADR-007 の adapter の規則にも書く):
  - koke-pipewire の FFI のモジュール `spa_fill`: 宣言だけに `#[allow(unsafe_code)]`、SAFETY を必須にする(koke-gpu と同じ形。3 の 18)。根拠: `pipewire-0.10.0/src/stream/mod.rs:248, 266, 415`、`buffer.rs:41`。
  - kokewm-core の `ShmBuffer::write_rows`: `copy_rows` の対で、クライアントの shm への書き込み(grim、xdpw の shm、カーソルのセッション)。Smithay の `with_buffer_contents_mut` は `*mut u8` を渡す(`SU/src/wayland/shm/mod.rs:280-283`)。プールの切り詰めは Smithay の SIGBUS の守りで受ける。
- バスと PipeWire のアドレスは app が明示に渡す(3 の 47)。

### 4.2 デバイスロストからの復帰

```rust
// app::recovery(純粋な部分)
pub(crate) enum GpuHealth { Running, Lost { at: MonoTime }, Rebuilding { since: MonoTime } }
pub(crate) struct RecoveryGuard { /* 60 s に 3 回で GiveUp。作り直しから 10 s で最初のフリップがなければ GiveUp */ }
impl RecoveryGuard {
    pub(crate) fn lost(&mut self, now: MonoTime) -> RecoveryStep;            // Rebuild | GiveUp
    pub(crate) fn tick(&mut self, now: MonoTime) -> Option<RecoveryStep>;    // 10 s の見張り
    pub(crate) fn flipped(&mut self);
}
// app(結線)
pub(crate) trait RenderDeviceFactory {
    fn create(&mut self, timeline_from: GpuPoint) -> Result<RenderDevice, GpuError>;   // 新しい timeline の initial_value
}
// koke-gpu(製品のビルドにある)
impl GpuDevice {
    pub fn epoch(&self) -> DeviceEpoch;
    pub fn mark_lost(&self);   // hang させずにロストを記録する。app は旗のあるときだけ呼ぶ
}
// GpuError に StaleDevice(古い世代のオブジェクトを新しいデバイスで使った)を足す
```
- 順: 検出(どの `GpuError::DeviceLost` も `State::gpu_lost`)→ 描画とキャプチャを止め、時計は pause と同じ扱い(callback は代わりのタイマ)→ Vulkan の持ち主を放す(KMS の鎖、GBM の BO、FB は残す。3 の 5)→ 古い `DeviceShared` の遅延の破棄を retire を待たずに行う → `vkDeviceWaitIdle`(すぐロストを返す)と破棄 → 作る(timeline の `initial_value` = 古い `last_submitted`)→ 世代を上げる(持ち主は次に使うときに作り直す)→ 全部の出力に「レンダリング状態の無効化」(ADR-011 決定 6)→ 全面のダメージで描く → `gpu recovered n=… epoch=…` と台帳をログに出す。10 秒以内に最初のフリップがなければ `Stop::Fatal`。
- 台帳: 作り直しの前と後で、同じクライアントと出力の集合なら同じ値(`gpu.*`、`vk_smithay.*`)。`gpu.devices` は 1。
- 試験:
  - L3: commit しない layer の surface(壁紙)を置いたまま 100 回作り直し、`gpu.devices` が 1、VRAM の台帳が基準線(F1)。
  - L2: 作り直しの後、`in_flight`、presenter、completion の待ちが 1 フレーム以内に空く(F4)。FakeKms で `modesets` が増えず、CRTC が消えない(R7)。
  - L2 の組み合わせ(R7): VT の pause 中と resume 直後のロスト、hotplug の落ち着きの間、`DesiredOutputs` の apply の途中、`hdr on` の途中、C# のホストと fcitx5 の起動し直しの途中。
- 本物の hang は防げない(画面は 7.5 秒以上止まる)。防ぐのはセッションを失うことだけ。

### 4.3 キャプチャ

```rust
// capture(純粋。源のキー K と読み手の fence R は型引数。OutputId や ExportId への写像は app)
pub(crate) enum CursorMode { Hidden, Embedded, Metadata }
pub(crate) trait FrameSink {
    fn wants(&self, now: MonoTime) -> Option<SinkRequest>;           // 期限、大きさ、カーソルのモード、求めるダメージ
    fn deliver(&mut self, frame: CapturedFrame) -> Result<(), SinkError>;
}
pub(crate) struct CaptureScheduler<K> { /* 源ごと: interval、間に合う間は interval ずつ、遅れたら取り直す、idle は 500 ms で送り直す */ }
pub(crate) struct CaptureHistory { /* バッファの年齢以降のシーンのダメージ + シンクが求めたダメージ */ }
pub(crate) struct BufferRing<R: ReadFence> { /* ストリームあたり 4、読み手の fence(§3.2 の (b'))、デバイスの世代 */ }
// koke-render
pub struct EncodeTarget { pub image: …, pub color: OutputColor, pub cursor: Option<CursorDraw> }
// CursorDraw はカーソルのタイルと出力の上の矩形。キャプチャは app が OutputColor::Sdr を渡す(= clip。3 の 11)
// wm::export(純粋)
pub(crate) struct ExportId(u64);   // 再利用しない
pub(crate) struct ToplevelInfo { id: ExportId, title, app_id, state, output }
pub(crate) fn diff(prev: &[ToplevelInfo], now: &[ToplevelInfo]) -> Vec<ToplevelChange>;
```
- シンクのトレイトは使う側の `capture` が持つ(ADR-007 決定 5 の「拡張トレイトは使う側が定義する」と同じ。A7)。実装は app に 3 つ(PipeWire、image-copy のセッション、1 回きりのスクリーンショット。設計書 §6.5)。koke-pipewire はトレイトを実装せず、自分の領域の API だけを出す(4.4)。偽物は core の testkit の `FrameSink` の偽物。
- 出力のキャプチャは `render_frame` の前に `OutputFramePlan` で encode を求め、出力のフレームと同じ submit で作る。ダメージがなく期限だけが来たら、永続のシーンから capture-only の submit。埋め込みのカーソルはキャプチャの encode がタイルを読み、メタデータと隠すモードでは読まない。
- 窓のキャプチャはセッションの始めの窓のスケールに固定したオフスクリーンに描く。M3 は自前の最小のオフスクリーン(キャプチャごとに 1 枚、台帳に数える)で、M4 の `SizeClassPool` に置き換える。キャプチャ中の窓は `CaptureScheduler` の interval で frame callback に答える(3 の 12)。
- GPU から shm への非同期の読み戻し(F6): 製品のアダプタは今 Offscreen も ExportMem も持たない(`testkit` の ExportMem だけで、待つ。調査 A shaders 9 の直し)。grim、xdpw の shm の道、PipeWire の memfd の道、カーソルのメタデータのビットマップは、同じ submit で host-visible のバッファへ copy し、完了は calloop の completion で受け、`ShmBuffer::write_rows` でクライアントのプールへ書き、そこで `Frame::success` を呼ぶ。台帳に `capture.readback` を足し、L3 で中身の一致を見る。
- ロストの間のキャプチャ(S6): 飛んでいたフレームは failed、`BufferRing` とオフスクリーンは新しい世代で作り直し、PipeWire のバッファは作り直して再交渉する(P5)。
- 数: `missed_frames`、`late_frames`、交渉の道、プールのバイト、キャプチャ中の出力の取りこぼし、`hdr_clipped`、今のセッションの一覧を IPC(`kokectl debug capture`)に出す。開始と終わりに INFO(クライアントの pid と exe。題は書かない。C4)。
- 直接スキャンアウトはまだないが、「キャプチャ中は直接スキャンアウトを止める」を不変条件として試験に書き、M5a が守る。

### 4.4 D-Bus と PipeWire

```rust
// koke-dbus::mutter(Mutter 互換の画面共有の面)
pub trait MutterBackend: Send + Sync {
    fn display_state(&self) -> Reply<DisplayState>;
    fn windows(&self) -> Reply<Vec<WindowEntry>>;
    fn start_cast(&self, req: CastRequest) -> Reply<CastStarted>;
    fn stop_cast(&self, id: CastId);
    fn open_service_connection(&self) -> Reply<OwnedFd>;
    fn screenshot(&self, req: ShotRequest) -> Reply<ShotResult>;
    fn inhibit_idle(&self, req: InhibitRequest) -> Reply<Cookie>;
}
pub struct Reply<T> { /* async-channel の bounded(1)。期限つき。zbus のスレッドを塞がない */ }
pub struct MutterHandle { /* Send。メインから: monitors_changed()、windows_changed()、cast_closed(CastId) */ }
// koke-dbus::logind(眠りの前後の知らせ)
pub enum SleepEvent { Preparing(InhibitorFd), Resumed }   // calloop のチャネルへ
// koke-dbus(共通)
pub enum DbusEvent { Ready, NameLost(&'static str) }
pub struct DbusConfig { session: Option<BusAddress>, system: Option<BusAddress>, faces: Faces }   // アドレスと面は app が明示に渡す
// koke-pipewire
pub struct VideoStream { .. }
impl VideoStream {
    pub fn new(remote: PipeWireRemote, name: &str) -> Result<Self, StreamError>;            // socket は明示
    pub fn offer(&mut self, formats: &[FormatOffer]) -> Result<(), StreamError>;            // DONT_FIXATE
    pub fn attach(&mut self, buf: BufferId, planes: BufferPlanes) -> Result<(), StreamError>; // dmabuf か memfd の fd、offset、stride、modifier
    pub fn queue(&mut self, buf: BufferId, meta: FrameMeta) -> Result<(), StreamError>;    // seq、damage、cursor、transform
    pub fn renegotiate(&mut self) -> Result<(), StreamError>;
    pub fn events(&mut self) -> Vec<StreamEvent>;
    pub fn fd(&self) -> BorrowedFd<'_>;                                                     // calloop は app が持つ
    pub fn dispatch(&mut self) -> Result<(), StreamError>;
}
pub enum StreamEvent { Negotiated(VideoFormat), Allocate { count: u32, format: VideoFormat }, Removed(BufferId), Paused, Streaming, Error(StreamError) }
```
- 名前(順に取る): `org.gnome.Mutter.ScreenCast`、`org.gnome.Mutter.DisplayConfig`、`org.gnome.Shell.Introspect`、`org.gnome.Mutter.ServiceChannel`、`org.gnome.Shell.Screenshot`、`org.freedesktop.ScreenSaver`(§6.4。F11、R10)。`DO_NOT_QUEUE` と `Ready` は 3 の 17。`org.gnome.ScreenSaver` と `org.gnome.Shell`(ShellVersion)は取らない: `org.gnome.ScreenSaver` はだれも求めず、`org.gnome.Shell` を取っても ScreenCast と Screenshot は変わらず、xdp-gnome が Access のダイアログを kokeWM に回すだけ(Access は gnome に振らない。3 の 16)。(2026-10-09 の X5 の結果。2026-10-10 に CP-M3-0 で確定した。12.1 の 4)
- 呼び手の検査は 3 の 46。
- Shell.Screenshot のメソッドごとの扱い(F11): Screenshot、ScreenshotArea、ScreenshotWindow は作る(PNG は png で書く)。FlashArea は何もせずに成功を返す。InteractiveScreenshot、PickColor、SelectArea は合成器の UI が要るので M6 まで NotSupported を返す。interactive な要求でのアプリの振る舞いを X5 で記録する。(2026-10-09、X5 で記録した: InteractiveScreenshot に NotSupported か `(false, "")` を答えると、アプリには応答 2 と空の結果。非 interactive の Screenshot で合成器が `(false, "")` を返すと、アプリには応答 0 と空の uri で成功に見える。P6a で失敗の返し方を決める)
- ServiceChannel は xdp-gnome に kokeWM への Wayland の接続(`ClientCaps` に `PORTAL_DIALOG`)の fd を渡す。その接続は portal のダイアログを他の窓の上に出し、xdg-foreign で親を付けられる。
- ScreenCast は API v4 の RecordMonitor と RecordWindow と `cursor-mode`。RecordArea と RecordVirtual は後(11 章)。
- `app::portal` の答えの元は `wm::export` と出力の表(契約の World ではない。A8)。

### 4.5 C# のホスト

- C# を 3 つに分ける(A13)。今は Default が exe で Host がライブラリ(`policy/Koke.Policy.Default/Program.cs`)。汎用のローダが特定のポリシーに依らないようにする。
  - `Koke.Policy.Host`(ライブラリ。Roslyn を知らない): `PolicySource`(FileSystemWatcher、150–300 ms の debounce、エディタの一時ファイルと artifacts を無視)、`PolicyGenerations`(collectible ALC。Sdk、Wire、Protobuf は既定の ALC に解かせて型を同じにする。`[PolicyEntry]` の static の `IPolicy Create(PolicyContext)` を探す。古い世代は Unload し、WeakReference で漏れを数え、K 個を超えたら終了コード 75 で終わる)、`GenerationalPolicy`(3 の 29)、`Markers`、`Watchdog`、`StatusReport`。世代の DLL は `IGenerationSource` で受ける。
  - `Koke.Policy.Compiler`(ライブラリ): `PolicyCompiler`(Roslyn、専用のスレッド、ImplicitUsings の代わりに global using を生成、PDB は埋め込み)、参照の組(3 の 30)、キャッシュ(3 の 31)、診断。
  - `Koke.Policy.Launcher`(薄い exe。合成の根): Host、Compiler、内蔵の Default を結ぶ。
- `Koke.Policy.Default` はライブラリにして Launcher に内蔵する。原本は skel の `policy/Default.cs` 1 つで、プロジェクトはそれをリンクとしてコンパイルする(内蔵と雛形がずれない)。
- Rust の設定(`[policy]`):
  - `source = "policy" | "builtin" | "none"`。`"policy"` は設定のディレクトリからの相対、`"builtin"` は内蔵の既定だけ(Compiler を読まない)、`"none"` はホストなしの FloatingPolicy だけ(今の既定)。既定は cargo のビルドで `none`、パッケージで `policy`(A12)。
  - `watch = true | false`(既定 true)。false のときは Compiler を読まず、RSS は今の約 51 MB のまま。Roslyn を温めるのは watch が有効なときだけ(A13)。
  - `notify = true | false`(既定 false。3 の 32、決めること 9)。
  - `host` は開発の逃げ道として残し、書いてあれば優先。既定の argv は `env DOTNET_EnableDiagnostics=0 dotnet <libdir>/policy/Koke.Policy.Launcher.dll`。場所はどちらのときも環境変数で渡す(3 の 32)。子の環境は許可リストで `DOTNET_*` を通さないので、要る値は argv の `env` で渡す(`core/app/launch.rs:33-48`)。
- 終了コードの約束(ADR-020 の追記。F10、A5):

| コード | ホストの意味 | kokeWM |
|---|---|---|
| 0 | kokeWM がストリームを閉じた(`ExitClosed`) | kokeWM が先に閉じていたら正常。閉じていないのに 0 なら失敗(利用者のコードの `Environment.Exit(0)`) |
| 1 | 失敗(接続が壊れた、プロトコルの誤り) | 失敗 |
| 2 | 使えるソケットがない | 失敗 |
| 75(EX_TEMPFAIL) | 起動し直してほしい(メモリの上限、漏れた世代) | 失敗に数えず、待たずに起こす。10 分に 3 回を超えたら失敗に数える |

- Supervisor は汎用のまま(fcitx5、`[[startup]]` も使い、Eager は「きれいな終了はサービスの選んだこと」とする。`core/app/supervisor.rs:37-45`)。`ExitKind::{Clean, Failed, RestartWanted}` を持ち、終了コードと「kokeWM が先に閉じたか」から ExitKind への写像は、サービスの spec(`ServiceSpec::exit_policy`)として app が渡す。PolicyHost だけの知識を純粋な Supervisor に入れないため(A5)。

### 4.6 置き場

```rust
pub(crate) struct Dirs { config: Option<PathBuf>, state: Option<PathBuf>, cache: Option<PathBuf>,
                         runtime: PathBuf, layout: InstallLayout }
pub(crate) struct InstallLayout { data: Option<PathBuf>, lib: Option<PathBuf> }   // bin の main.rs が作り、引数で上書き
pub(crate) fn materialize(src: &Path, dst: &Path, module: &str, manifest: &mut Manifest) -> Result<Outcome, DefaultsError>;
// Outcome: Copied | Present(写さない)| Declined(一度写した記録があり、消されている)。三方比較の Updated / KeptModified / Conflict / Adopted は後
```

| 場所 | 引数 | 規則(引数がないとき) |
|---|---|---|
| config | `--config-dir` | `$XDG_CONFIG_HOME/kokewm`、なければ `$HOME/.config/kokewm`、どちらもなければ None(今と同じ) |
| state | `--state-dir` | `--config-dir` があれば None。なければ `$XDG_STATE_HOME/kokewm`(なければ `$HOME/.local/state/kokewm`) |
| cache | `--cache-dir` | state と同じ規則で `$XDG_CACHE_HOME/kokewm`(なければ `$HOME/.cache/kokewm`) |
| data、lib | `--data-dir`、`--lib-dir` | bin の `main.rs` が `option_env!("KOKEWM_DATADIR")`、`option_env!("KOKEWM_LIBDIR")` から作る。cargo のビルドでは None |
| runtime | — | `$XDG_RUNTIME_DIR/kokewm-<display>/`(ソケットと同じ名付け) |

- `--config-dir` だけを渡すと state と cache は None(印を書かず、写さない)。プロセスの中の GPU の試験がユーザーの `~/.local/state` に書かないため。
- 本物のセッションは明示する(A3): `u4-session.sh` はユーザーの設定のディレクトリを `--config-dir` で渡す(`scripts/u4-session.sh:89-92, 114`)ので、`--state-dir "${XDG_STATE_HOME:-$HOME/.local/state}/kokewm" --cache-dir "${XDG_CACHE_HOME:-$HOME/.cache}/kokewm"` も明示する。`tty-run.sh` はセッションのディレクトリの `state/` と `cache/` を渡す(`scripts/tty-run.sh:559`)。e2e は Sandbox の私的な XDG_* と `target/stage`。こうしないと、本物のセッションで印、キャッシュ、写しがすべて止まり、s7-reload や U5 が隔離と last-good を確かめられない。
- `app::dirs` を唯一の決め手にし、今の `app::config::config_dir` と `config::load::default_dir` をそこへ移す(`--check-config` も同じ表を使う。A12)。kokewm-core はビルドの環境を読まない(A11)。
- L0 の表: 「引数なし」「`--config-dir` だけ」「`--config-dir` + `--state-dir` + `--cache-dir`」の 3 行と、相対と空を断る。

## 5. 作業の分け方

規則は M2 と同じ: テストを先に書き赤を見る。ビルドとテストは `flock target/locks/build.lock scripts/capped.sh` の下で、作業者ごとに worktree と `target/worker-*` の `CARGO_TARGET_DIR`(worktree の間で共有しない)。`/tmp` に書かない。変異は写しでだけ。ユーザーのデスクトップの Wayfire、fcitx5、portal、PipeWire に触らない。試験の隔離は環境を外すだけでなく、アドレスを明示する(3 の 47): `WAYLAND_DISPLAY`、`WAYLAND_SOCKET`、`DISPLAY`、`DBUS_SESSION_BUS_ADDRESS` を外したうえで、D-Bus と PipeWire に触る試験と実行は Sandbox の中で、Sandbox のアドレスを明示に渡して回す。

**いつ回せるか**(決定 1。S3、R17):

| 種類 | S7a / S7 の間 | その外 |
|---|---|---|
| 文書と設計 | 可 | 可 |
| `check.sh`、`check-cs.sh`、ビルド | 不可(計る実行の間は何も回さない。M2 の S のときと同じ。待つ間は文書だけ) | 可 |
| `check-gpu.sh`(L3、e2e)、X5、キャプチャのゴールデン、ロストの L3 | 不可 | 可(`desktop-fingerprint.sh` を前後に。`target/locks/no-gpu` があれば始めない。3 の 42) |
| 本物の GPU の hang | S7 の最後の任意の 1 回だけ(決めること 3、その場の同意。7.2) | 不可 |
| kokectl | 読むだけ、頼まれたとき | 試験の Sandbox の中だけ |
| `~/.config/kokewm`、ユーザーの portal / PipeWire / バス | 読むだけ(S7 の portal の操作は手順書でユーザーが) | 触らない(試験は `--config-dir` の写しと Sandbox) |

U5(ネスト、任意)の間も S7a / S7 と同じ扱いにする。

**チェックポイント**: CP-M3-0、CP-M3-1a、CP-M3-1b、CP-M3-2。軽いレビュー(1 人で観点を回す)と、`check.sh`、`check-cs.sh`、`check-gpu.sh`、docs、`m3` へのコミット(直前に gpg-agent をユーザーに準備してもらう)。Codex の見直しは CP ごとに小さく出す(最後にまとめず、週の上限に当たりにくくする。R5)。main へのマージの前に残りを見直す。(2026-10-10、波 4 の統合)CP-M3-2 は波 4 の C3、C4、P5–P7、P1 の e2e、カーソルのセッション、`PORTAL_DIALOG` の積み方と、統合で書いた P7 の e2e を見る(`docs/design/judgment-log.md` の 17 章の「CP-M3-2 で確かめるもの」)。CP-M3-1b はその前に、その直しの波で閉じる。(2026-10-10、CP-M3-1b と CP-M3-2 の直しの統合)CP-M3-1b と CP-M3-2 は、それぞれの直しの波(E1–E3、F1–F3)で閉じた。確かな critical と major は全部直し、後に回した minor は記録の 5 章。

### M3-0: 準備(7.25–8.85 週 + Z15)

| ID | 内容 | 週 | 主なテスト |
|---|---|---|---|
| Z1 | Smithay を上げる(最初のコミット): 写し直し、patch 1–5 の当て直し(upstream に入ったものは外す)、`kokewm.patch` の検査、drm-ffi の写しの確かめ、M2 の Codex の見直しの B2-02 と B6-06 の直し(下の「M2 の Codex の見直しから」)、ADR-002 の追記、ADR-002 の決定 2(上げの周期と週次のカナリア)を置き換える新しい ADR(3 の 2。2026-10-09 のユーザーの決定。書いたら ADR-002 を「一部置き換え済み」にする)。**済み(2026-10-09)**: cf43a02(upstream の master、2026-10-08。928d4a9 から 21 コミット)に上げた。patch 1–5 は外さずに当て直し、6(B2-02。R-01 の形)と 7(B6-06)を足して `kokewm.patch` は 7 つ。`Cargo.lock` と drm-ffi の写し(0.9.1)は変わらない。ADR-002 の追記 M3-0 の Z1、ADR-025(草案。CP-M3-0 で確定。2026-10-10 に確定した)、ADR-015 と ADR-017 の追記。R-01 の条件は終わった | 0.5–0.75(B2-02 と B6-06 の patch の分は数えていない。9 章) | `check.sh`、`check-gpu.sh`、IME / VK / キーボードの e2e、B2-02 と B6-06 の赤の試験、lock の境の試験 |
| Z2 | デバイスロストからの復帰(3 の 5–7、4.2): デバイスの世代、`mark_lost` と `--debug-allow-gpu-lost`、`VkTexture` の弱い参照、ロストの後の破棄、`gpu.devices`、timeline の `initial_value`、全出力の状態の無効化、KMS を残す、失敗と 10 秒の規則、ADR-021、s7-hang の道具(15 秒で自分で終わるループ。自動の試験では走らせず、名前で門が止める) | 2.25–2.75 | L0: `RecoveryGuard`(60 秒に 3 回、10 秒)。L2: 偽のレンダラで 100 回、組み合わせ、待ちが 1 フレームで空く、FakeKms の modeset 0、旗なしは断る。L3: 本物の作り直し 100 回(commit しない layer の surface つき)、`gpu.devices` 1、ゴールデン、validation、台帳。e2e: `nested_device_lost`。(2026-10-09、波 1b の最初の波、**一部済み**。入ったもの: koke-gpu の `DeviceEpoch` と `GpuError::StaleDevice`(`cross_device` が別の世代と別のデバイスを分ける)、`mark_lost`、`discard_deferred`(先に `vkDeviceWaitIdle`)、timeline の `initial_value`(`DeviceOptions::timeline_from`)、台帳 `gpu.devices`、純粋な `RecoveryGuard`(L0: 60 秒に 3 回、10 秒の見張り、窓)、`--debug-allow-gpu-lost` と `kokectl debug gpu-lost`(旗がなければ断る。L2)、両バックエンドの `on_device_lost`。L3 は `resources_of_an_earlier_generation_are_stale`、`discard_deferred_waits_for_the_work_in_flight` と koke-gpu の `device::gpu_tests` の 3 本。ADR-021(草案)と ADR-005、011、014 の追記。ロストは今までどおり終了コード 1 で終わる(途中の段で、2.4 の戻り道ではない)。残り(次の波、作り直しの波): Vulkan の持ち主の放しと作り直し(`RecoveryStep::Rebuild` の腕)、`VkTexture` の弱い参照、全出力の無効化(`InvalidateReason::DeviceRebuilt`)、KMS を残す、クライアントのバッファの上げ直しと飛んでいたもの、10 秒の見張りと最初のフリップの結線、旗の短い窓、偽のレンダラの `DeviceLost`、L2 の 100 回と組み合わせ、L3 の作り直し 100 回、e2e `nested_device_lost`、s7-hang の道具と門。下の「M2 の Codex の見直しから」の Z2 は B1-07 のほかは作り直しの波)(2026-10-09、作り直しの波、**済み**(s7-hang の道具を除く)。計画 `target/m3-0/z2-rebuild/plan.md`、ユーザーの決定 Q1–Q7。入ったもの: koke-gpu の `open_with_diagnostics`(世代で 1 つの診断)、`discard_deferred(retire_wait)` の `QuiesceOutcome`(`Idle`、`LostRetired`、`LostUnproven`)と試験の注入(A-1)。vk_smithay の `VkTexture` を表の素性つきの弱いハンドルに(`TextureTable`、`VkSmithayError::StaleTexture`、台帳 `vk_smithay.textures`)と Smithay の patch 8(`ContextId::retire`、退いた文脈を surface の次の import で刈る。Q5 で承認)(A-2)。`app::recovery` の作り直しの順と判断(`RebuildHost`、`RenderDeviceFactory`、`RealLoss`、`RecoveryLimits`、`--debug-rebuild-real-loss`)、`InvalidateReason::DeviceRebuilt` と `rebuild_device`、`OverlayCache::forget_images`、completion の古い登録の取り外し、`VkRenderDeviceFactory`、`OutputsRebuild`、両バックエンドの結線、10 秒の見張り(`from` より後の点のフリップだけ数え、pause と全 head の消灯の間は止める)、古いデバイスが残れば終了コード 1(`OldDeviceRetained`)、`VkRenderer::retire`、ログの行(B)。e2e の `nested_device_lost` と C2、C3、s7-hang を名で断る門、tty-run.sh の s7a-lost、tty_report の黒い時間と S7 の受け入れの判定(C)。試験は計画 6 章の A1–A10、B1–B17、C1–C4、C6、C7(赤の記録は git の外の `target/m3-0/z2-rebuild/red/`)。計画の Q2 で、作り直しの後に同じ大きさの configure は送らない。残り: S7a、S7(s7-hang の道具と実行の種類は人の判断を待つ。C5 もそれと一緒)、Z2-R0 の ANV の半分、B14 のポリシーのホストの再起動(TTY の GPU の台はサービスを起こさない)。見積り: この波は計画で 2.45–2.95 作業週で、Z2 の残りの予算を超える。CP-M3-0 で知らせる(2.4 の期限。12.1 の 6))(2026-10-10、CP-M3-0: **済み**(S7a と S7 の実行のほかの道具、門、判定)。上の残りのうち s7-hang の道具と tty-run.sh の s7-hang の実行は 5b530af で入った(7.2)。CP-M3-0 の見直しで 10 秒の見張りを作り直しの終わりから数えるよう直した(C2-01)。残り: S7a、S7、Z2-R0 の ANV の半分、B14。超過は 12.1 で確かめる)(2026-10-10、CP-M3-0 の閉じ: ADR-021 を確定した。超過は 12.1 の 6 で知らせ、計画は変えずに進める) |
| Z3 | パスごとの GPU の時刻(timestamp の query をフレームのスロットごとに、retire で読む。シーン、backdrop、encode)、stats、`kokectl debug frames`、`tty_report` の分け方(3 の 52) | 0.5 | L3: 時刻が単調で和がフレームに収まる。費用の計測。L0: 分け方の表。(2026-10-09、波 2、**済み**。koke-gpu の純粋な `timing`(`TimestampClock`、`Section`、`SubmissionTimes`)と `device/timestamps`(デバイスごとに timestamp の query の pool 1 つ、submit のスロットごとに 32 の範囲、`Submission::mark_time`、timeline が点を過ぎた後に WAIT なしで読み、最新の 64 を持つ。timestamp のない queue は `Unknown`。台帳 `gpu.query_pools`)、koke-render の `pass_times`(`Renderer::frame_times`。upload、scene、backdrop、encode)、app の `frame_times::RecentFrames`(出力ごとに 120 フレーム)、stats の `gpu_*` と TTY の `t_damage`、`Request::DebugFrames` と `kokectl debug frames`、e2e の `tty_report/misses`(3 の 52: 期待の vblank から(前の 60 フレームの GPU の最大 + 1 ms)を引いた期限より後のダメージは late-commit、そうでなければ commit が期待の vblank 以後なら kokeWM の CPU、前なら GPU)。費用は 2.1 の 3。作り直しでは pool は古いデバイスと一緒に落ちる(L3 `a_rebuild_leaves_no_query_pool_of_the_old_device`。ADR-021 の追記)。見直しで、範囲のないまま作られたスロットが後で空いた範囲を取るように直した(`take_slot`)。ADR-005、ADR-014、ADR-021 の追記。赤の記録は git の外の `target/m3-0/wave2/red/`。残り: tty-run.sh の awk の要約は古い分け方のまま(tty_report は新しい分け方)、印のない submit(upload、import、読み戻し)も最新の 64 の枠を使う(C2 のキャプチャの submit で見直す)、時刻のないデバイスの起動のログの行はない)(2026-10-10: 残りの 1 つ目(tty-run.sh の要約の分け方)は S7a の準備で tty_report にそろえた。CP-M3-0 の見直しで TTY の `t_damage` を damage の付いた時刻に直した(C2-02。3 の 52)) |
| Z4 | shm を staging へ直接写す、送り先の再利用 | 0.5 | L3: 中身の一致。`#[ignore]` の計測(DP-2 の 4K)。(2026-10-09、波 2、**済み**。koke-gpu の `GpuDevice::upload_staging` と `UploadStaging::rows()`(呼び手が staging に行ごとに書く。全部の行を渡さなかった staging は `ContractError::UnfilledStaging` で断る。使い回したメモリには前の upload の画素が残るため)、unsafe のない `upload_layout` と `staging_pool`(完了した idle のバッファを、容量が len 以上 2×len 以下で小さいものから使い回す。4 本と 128 MiB まで、使われずに 600 の完了した submit で放す)、台帳 `gpu.buffer.staging_idle`。koke-render の `texture_filled_by` と `update_texture_filled_by`。kokewm-core の `ShmBuffer::copy_rows`(プールから staging へ行ごとに `width × 4` バイトだけを 1 回写す。unsafe のブロックは 2 つから 1 つ)と `check_size`(1×16384、stride 131068 は拒まず 64 KiB を上げる)。L3: 4 つの shm の形式の中身の一致、7 つのダメージの形(commit ごとにプール全体を反転)、10 回の commit で 1 本の使い回し、走っている upload の staging は使わない、後継のデバイスは古いデバイスの staging を使わない。計測は 2.1 の 4。ADR-005、ADR-014、ADR-021 の追記。idle の上限の値は作業者の選んだもので、2026-10-10 に CP-M3-0 で今の値のまま確定した(4 本、128 MiB、使われずに 600 の完了した submit で放す。12.1 の 3)。release のビルドと DP-2 の数は S7a) |
| Z5 | ADR-006(実装は M3 の Z5b)。**草案は済み**: `docs/adr/0006-time-model.md`(2026-10-09) | 0.25 | — |
| Z6 | ADR-010 の草案(3 の 9–13、4.3)。**草案は済み**: `docs/adr/0010-capture-scheduling.md`(2026-10-09) | 0.25 | — |
| Z7 | 契約 v2 の設計: ADR-022 の草案、同じパッケージに足す `.proto` の案、凍結した handshake の形、宣言の寿命(3 の 49)、SDK の公開 API(3 の 50)。実装は M3 の Z7b。**草案は済み**: `docs/adr/0022-policy-contract-v2.md` と `docs/design/policy-v2-proto-sketch.md`(2026-10-09) | 0.5 | — |
| Z8 | X5(3 の 14): 専用のバスで xdp-gnome 50 と偽の Mutter(python)、本物の mutter の introspection と呼び出しの記録、ServiceChannel なし、interactive な Screenshot、標準のサービスのディレクトリの実行、名前を取り直したときの xdp-gnome、xdg-permission-store | 0.5–0.75 | 記録を `docs/research/evidence/m3-x5/` に。**未決(2026-10-09、波 1b の統合)**: testkit の `Sandbox::env` は `DBUS_SYSTEM_BUS_ADDRESS` を置かず、`Sandbox::check` は置かれたときだけ Sandbox のものかを見るので、`Sandbox::command` の子の system bus は本物の system bus(`/run/dbus/system_bus_socket`)に落ちうる。専用の system bus(`PrivateBus`)を使う Z8 で、`env` が既定で Sandbox の system bus を置くか、`check` が未設定を断るかを決める(今は直さない)。→ **閉じた(2026-10-09、波 2 の Z8)**: 両方にした。`Sandbox::env` は既定で Sandbox の system bus の socket のパス(試験が `PrivateBus` の System を起こすまで死んでいる)を置き、`Sandbox::check` は未設定を断る。`app::launch` も明示の `DBUS_SYSTEM_BUS_ADDRESS` を子へ渡す(e2e の中の kokewm のクライアントも本物の system bus に落ちない)。(2026-10-09、波 2、**済み**。判定は 2.4 と 3 の 14。記録は `docs/research/evidence/m3-x5/`(自分で書いた `x5.py`、`fake_mutter.py`、`monitor.py`、`collect.py`、名前と型の表、消毒した記録、ダイアログの写真)。mutter の XML と gnome-shell の screenshot.js は repo に入れていない(ADR-001 の追記 M3-0 の 3)。契約の e2e `fixture_xdp_gnome_contract`(全部の段。3 つの正規化した記録を `contract/*.txt` と比べる。続けて 3 回同じ)と、段に入れない ignored の記録の試験 4 つ。testkit の `HeadlessSway::start_with_services` と `HeadlessSway::sandbox`。計画の文に返したもの: 2.2 の 3、3 の 16、3 の 46、4.4、P7、6.2、8 章) |
| Z9 | X4: Roslyn の計測(済み、2026-10-08) | 0(済み) | `docs/research/evidence/m3-x4/` |
| Z10 | `app::dirs`(唯一の決め手。`config_dir` と `default_dir` を移す)、`--state-dir`、`--cache-dir`、`InstallLayout` と `--data-dir`、`--lib-dir`、JSON(packages.lock.json、global.json、conformance の JSON 14 本)と生成物 2 つ(`Policy.g.cs` と `crates/koke-policy/src/wire/kokewm.policy.v1.rs`)を覆う REUSE.toml、SPDX の欠けで落ちる検査(`docs/research/evidence/` のスパイクのコードは見ない)。生成物 2 つと範囲は 2026-10-09 のユーザーの決定(ADR-001 の追記)。**済み(2026-10-09、波 1b)**: `app::dirs` の `Dirs::resolve`(設定、状態、キャッシュ、データ、lib、実行時の場所。`--check-config` も同じ表)、`--state-dir`、`--cache-dir`、`--data-dir`、`--lib-dir`(どれも絶対パスだけ)、bin の `InstallLayout`(ビルド時の `KOKEWM_DATADIR`、`KOKEWM_LIBDIR`)、スクリプトのセッションの状態とキャッシュの置き場の明示、`REUSE.toml`、`scripts/check-spdx.sh`(`check.sh` が回す。`third_party/` を見ないことは ADR-001 の照合の追記の 3 のとおりで受け入れた)。ADR-001 と ADR-020 の追記 M3-0 の Z10。赤の記録は git の外の `target/m3-0/wave1b/z10-red/` | 0.4–0.5 | L0: 場所の表(3 行、相対と空を断る)。検査が見本の欠けで落ちる |
| Z11 | ADR-001 と ADR-007 の追記、ライセンスの検査、adapter の依存の表、unsafe の場所(koke-pipewire の `spa_fill`、`ShmBuffer::write_rows`)、`Connection::session` / `::system` の検査、zbus、async-channel、pipewire、png、sha2 をオフラインで解く試し(Z1 の取得の前。だめなら決めること 1)。**済み(2026-10-09)**: `check-deps.sh` にライセンス、adapter の表、unsafe の場所の表、既定のバスの検査を足し、e2e の `dependency_rules` の 5 本で見本の違反が落ちる。オフラインの解決の試し(写しの workspace。記録は git の外の `target/m3-0/wave1/z11-resolve/`)で、zbus 5.14.0、async-channel 2.5.0、pipewire と libspa 0.10.0、png 0.18.1、sha2 0.11.0 がキャッシュで解けた(82 のパッケージが足され、今のロックの版は動かない。tokio は入らない)。M3 の新しい crate に取得の要るものはなく、Z1 の取得は Smithay の上げだけで済んだ。ADR-001、ADR-007、ADR-014 の追記 M3-0 | 0.5–0.75 | `check-deps.sh` の新しい検査が見本の違反で落ちる |
| Z12 | 試験の基盤: Sandbox の dbus-daemon(session と system)と最小の pipewire の起動の枠(本物のアドレスを断る、装置の fd の検査)、偽のレンダラの `DeviceLost`、e2e の煙と全部、`desktop-fingerprint.sh` の新しい事実(6.4)、`check-gpu.sh` の `no-gpu` の門と 2 秒の fence の待ち、スクリプトのクライアントの group の後片付けを pidfd か cgroup へ(M2 の Codex の R-03)、`tty-run.sh` のデスクトップの CRTC の割り当ての門(M2 のマージの前のセッションの B)。**済み(2026-10-09、波 1b)**: testkit の `addresses`(本物のアドレスと既定に任せるアドレスを断る L0)と `daemons`(`PrivateBus` の session と system、`PrivatePipeWire`。装置の fd の検査)、`Sandbox::check` の system bus と PipeWire の変数、`scripts/e2e-tiers.sh` と `check-gpu.sh --tier smoke|full`、fingerprint の新しい事実、`no-gpu` の門(`check-gpu.sh` は 75 で終わり、`GpuSlot` も断る)と `koke_gpu::testing::FENCE_WAIT`(2 秒)、`scripts/gate-env.sh`(B10-06)、`kokewm --reap-leftovers`(R-03)、`tty-run.sh` の `desktop_routing_gate`(B)。偽のレンダラの `DeviceLost` は Z2 が作る(波 1b の分け方) | 0.75–1(R-03 と B の分は数えていない) | 枠の煙、本物のアドレスを断る L0、fingerprint の試験、R-03 の赤の試験、B の赤の試験。(2026-10-09: どれも赤を見てから緑。赤の記録は git の外の `target/m3-0/wave1b/z12-red/`) |
| Z13 | ディスクの整理(名指しの形だけ)、作業者の数の上限、2 段の下限(3 の 4) | 0.1 | 空きが 60 GB より上。(2026-10-10、CP-M3-0: 状態の記録がなかった。2 段の下限と作業者の数は M3-0 の作業者の決まりとして使っている(空きは 2026-10-10 に 119 GB)。整理そのものの前と後の大きさの記録はないので、済みとするかを 12.1 で確かめる)(2026-10-10、CP-M3-0 の閉じ: 12.1 の 7 で知らせた。この項に別の指示はなく、記録はないまま、2 段の下限と作業者の数の決まりを使い続ける) |
| Z14 | 基準線: session のビルドで取りこぼしを分ける(3 の 52。実機は S7a) | 0.25 | `tty_report` の表。(2026-10-09、波 2、**済み**。e2e の `tty_report::baseline`: head ごとと all の取りこぼしの表(期待のフリップ、取りこぼし、late-commit、kokeWM CPU、kokeWM GPU、unclassified、no GPU window)と時刻の表(render-commit、パスごとと合計の p50/p99、合計の最大)を、フレームを見るどの実行の報告にも note で出す(条件ではない)。stats のファイルだけから同じ表を作る `#[ignore]` の `tty_report::tests::stats_baseline`。`stats_log::Flip` の `gpu: Option<GpuPasses>`。testkit の `PacedDisplay` と `TestClient::redraw`、kokewm-core の `#[ignore]` の `headless_baseline`(DP-2 の 4K 144 Hz の `FakeScanout`、session のプロファイル、50 秒を 3 回。kokeWM の取りこぼしは期待のフリップ 7199、7199、7200 のうち 1、1、0。7.1)。残り: tty-run.sh の s7a-baseline の実行と tty_report の期待(S7a の準備。2.1 の 9。2026-10-09 に済み。7.1 の「S7a の準備」)、headless の 2 つの取りこぼし(どちらも始めから 32–33 秒)の原因(Z15 の手がかり))(2026-10-10: 実装済み。残り: C2-02 の直しの後の `headless_baseline` の取り直し(`#[ignore]`。ユーザーの許しを得て回す。7.1)、実機の数は S7a)(2026-10-10、取り直した。CP-M3-0 で許しを得て、C2-02 の後の木で 50 秒を 3 回: kokeWM の取りこぼしは期待のフリップ 7190、7196、7173 のうち 8(CPU 2、GPU 6)、4(GPU 4)、26(CPU 4、GPU 22)。前は 1、1、0。late-commit は 6 回とも 0。GPU の時間は前と同じ(合計 1.61/1.69 ms)。数の増えは、同じ機械と Arc の GPU で動いていたユーザーのデスクトップの負荷と読むが、この 3 回では示せない(推測。Z15 の手がかり)。C2-02 は取りこぼしを原因の間で動かしていない(1 つは `t_damage` で kokeWM CPU に入り、描き始めで数えれば late-commit になるもの)。7.1。残り: 実機の数は S7a) |
| Z15 | 合成器のせいの取りこぼしを直す(S7a の結果次第。要るなら 0.5–1.5。止めるのは C2 以降だけ。2.4) | 0–1.5 | S7a の数、計測 |
| Z16 | pause 中の終了で、paused の fd に DESTROYPROPBLOB を出さない(B3-05。HDR の blob は fd の close に任せ、`KmsDevice::drop` は ioctl を出さない。`FakeKms` と既存の試験 2 本の期待を改め、ADR-008 決定 11 に追記する。ユーザーの決定、2026-10-08。S7a の前) | —(仕分けの見積りで暦 0.5 日。9 章) | L2: HDR → pause → drop で、paused の fd に ioctl がなく、台帳が基準に戻る(`a_paused_device_let_go_leaves_its_blob_to_the_fd_close`)。**済み(2026-10-09、波 1b)**: `a_paused_device_let_go_leaves_its_blob_to_the_fd_close` ほか。ADR-008 の追記 M3-0 の Z16 |
| Z17 | ADR-009 決定 4 の関門にカーソルを戻す(2026-10-09 のユーザーの決定。ADR-009 の追記): `app::tty::gpu_tests::brightness` に、DP-2 の HDR の head の白い窓の上に組み込みの矢印(`cursor::arrow`)を置く場面を戻す(M2 の第 5 波で `--debug-cursor` とともに外れた)。コードだけの変更で、決定 4 の文は変えない | 0.1–0.25 | L3: 決定 4 のとおり、窓の白(4 隅)が PQ(203) ± 1、カーソルの黒い縁(コード 0)が画面にあり、カーソルを含む SDR の内容が 595 以下(`a_white_window_and_the_cursor_stay_at_sdr_white` の形)。パターンの場面の明るさの上限もカーソルつきで。**済み(2026-10-09、波 1b)**: 明るさの関門の場面にカーソルを戻した(パターンの場面も)。ADR-009 の追記 M3-0 の Z17 |
| Z18 | `geom_bridge` を通らない変換を寄せる(2026-10-09 のユーザーの決定。ADR-012 の追記): `app::windows::smithay_size`、`app::tty::heads` のモードの大きさ、`app::ime::popup` の `input_popup_hit`、`elements::scene` の `Scale::from` を `geom_bridge` の名前のある関数にする。`app::popups::area_from` と `app::layers::usable_area` は丸めと clamp をその module に残し、その中の型の変換だけを `geom_bridge` に通す | 0.1–0.25 | L0: 新しい関数の丸め(round half away from zero、負の値、非有限値)。既存の窓の configure、popup の区域、layer の区域、IM の popup の当たりの試験が変わらず通る。**済み(2026-10-09、波 1b)**: 6 か所を `geom_bridge` の名前のある関数に寄せた。ADR-012 の追記 M3-0 の Z18 |
| Z19 | 補助のコマンドを `app::launch` の `posix_spawn` で起こす(2026-10-09 のユーザーの決定。ADR-014 と ADR-020 の追記): `app::ime_service` の `busctl`、`app::env_import::user_managers` の `systemctl --user` と `dbus-update-activation-environment`。空の信号マスク(ADR-020 決定 3)、標準出力を pipe で読む、期限で SIGKILL して刈る。kokewm-core の製品のコードから std の `Command` がなくなる(試験と testkit は別) | 0.25–0.5 | L2: 補助のコマンドの子の信号マスクが空(`/proc/self/status` の SigBlk を写す偽のコマンド。今の `Command` では赤)、標準出力と終了の状態が届く、期限を過ぎた子が SIGKILL で刈られる。IME と環境の import の既存の試験が通る。**済み(2026-10-09、波 1b)**: `app::launch::helper_command::run_helper`。kokewm-core の製品のコードに std の `Command` はない。ADR-014 と ADR-020 の追記 M3-0 の Z19 |

**依存**: Z13 → Z11 の解決の試し(オフライン)→ Z1(だめなら Z11 の分を同じ 1 回の取得に入れる。決めること 1)。Z1 → Z2、Z3、Z4(Smithay のアダプタに触れるもの)。Z12 → Z2 の L2、Z8。Z3、Z4 → Z14 → S7a → Z15 → C2。Z10 → K2、H4、H5。Z11 → P2、P5。Z8 → P2–P7。Z6 → C0–C4。Z7 → Z7b、H1。Z9 → H2(済み)。Z1 → Z18(Smithay の幾何の型に触れるので、上げの後)。Z17 → C0(カーソルをタイルへ移すときも、この関門を通す)。Z19 はほかに依存しない(Z12 の門の環境の前でも後でもよい)。

**CP-M3-0**(観点: 復帰の正しさと資源の寿命(古いデバイスが落ちる、KMS が残る)/ Smithay の差 / 時間の模型 / 置き場(試験がユーザーの状態を書かない)/ 試験の隔離(アドレス、PipeWire の装置))→ **S7a** → 直しの波 1b。

**M2 の Codex の見直しから**(M3-0 の項目の試験の条件に足すもの。理由と赤の試験の詳細は `target/codex-review/B<n>-triage.md`):

- **Z1**(Smithay の上げ):
  - 上げの後も通ること: B1-02(`damage_since` と `DamageSnapshot::add` がまだ union しないなら、upload の正規化はそのまま要る)、B2-04(同期 subsurface の commit は transaction を積まない。その赤の試験と守りの試験)、B4-04(`smithay::reexports::input` の `seat_button_count`)、B4-05(源ごとの吸収。reset の試験の 2 つの変種)、B5-01(calloop の `PostAction::Reregister`。`a_client_that_pipelines_does_not_hold_the_loop`)、B6-02(dialog の付け替えの 3 つの試験。Smithay の `XdgToplevelSurfaceRoleAttributes::parent` を app の層で書き換える。M2 の波 2)、B8-01(cursor を戻す規則、`allow_setting_cursor`、`unset_grab` の戻し。lock の上の cursor の 4 つの試験。M2 の波 2)。
  - 上げの後に回し直す lock の境の試験(Smithay の seat、キーボード、ポインタ、`set_cursor` の規則に頼る): B4-01 の 6 つ(`input_held_across_the_unlock_reaches_the_lock_and_not_the_desktop` など。M2 の波 1)、B4-02 の `a_key_held_at_the_unlock_goes_up_on_the_lock_surface_and_not_to_the_desktop`(M2 の波 2)、B8-01 の `a_cursor_surface_a_drag_source_set_is_not_drawn_over_the_lock`、`a_cursor_surface_set_under_a_popup_grab_is_not_drawn_over_the_lock`、`a_drag_and_its_icon_end_when_the_screen_locks`、`only_the_lock_clients_cursor_surface_is_drawn_while_locked`(M2 の波 2)。`check.sh` の中で走るので、緑であることを確かめる。
  - 読み直すこと: B2-01(`wayland/shm/handlers.rs` の `create_buffer` の検査)、B3-07(drm-ffi の版が動けば、`card.rs` の `get_connector` の count_modes の扱い)、B5-06(wayland-server の `bind_absolute` が `<name>.lock` の flock をソケットの生涯の間持つこと)、B3-09(GETCONNECTOR の「2 回同じ数が返るまで」の loop の上限が upstream の drm-rs に入ったか。drm-ffi の patch には入れていない)、B3-03(libseat の `dispatch(0).unwrap()` と `disable().unwrap()`。seatd の構成の既知の制限として記録だけにした。ユーザーの決定、2026-10-08)、B5-UD3(wayland-backend の rs サーバが 1 つのクライアントを WouldBlock まで読むか。読んだ結果を 11 章の候補に書く)。(2026-10-09: 結果は ADR-002 の追記 M3-0 の Z1 の 4 と 6。B3-09 は drm-rs を取っていないので見ていない)
  - B3-04: 上げの後も、主ノードの `Unable to become drm master` の WARN は 1 回残る(unprivileged の正しい状態)。消えるのはレンダーノードの 1 回だけ(m2-plan 15.14)。
  - Smithay の patch 1–5(`third_party/smithay/kokewm.patch`): 新しい rev に当て直すか、upstream が同じ直しを入れていれば外す。patch 5(xdg の装飾の destroy のフック。B6-05。M2 の波 2b)は upstream の master にもなく、upstream の 0decc2b が同じ Dispatch の impl の SetMode の腕を変えるので、当て直しが要る(2026-10-09: 1–5 とも当て直した。外したものはなく、5 は 2 行ずれて当たった)。外しても当て直しても、その patch の試験が通ること(1、2、4 は explicit sync の GPU の試験、3 は `a_hidden_popups_surface_commits_without_its_role_and_shows_again`、5 は `a_destroyed_xdg_decoration_leaves_the_window_to_its_client`、`a_decoration_destroyed_before_the_first_commit_decorates_nothing`、`a_decoration_made_again_before_the_first_buffer_is_configured`(patch 5 は破棄で `initial_decoration_configure_sent` も戻す。R-02。M2 の波 3)。`third_party/smithay/README.md`)。
  - Z1 で直す(ユーザーの決定、2026-10-08): B2-02(同期 subsurface のまだ当てていない commit を後の commit が置き換えると、`DrmSyncobjCachedState::merge_into` が前の release point をすぐ signal する。置き換えた点をバッファの解放まで持ち越す。M2 のマージの条件 2 の例外。B2 の仕分けの赤の試験)と B6-06(`start_drag` の origin を Smithay が捨てる。press を受けた surface から subsurface の親をたどって origin に当たれば受ける。mutter と同じ。B6 の仕分けの (a)(b) の赤の試験)。upstream が直していなければ Smithay の patch として足し(ADR-002 の追記。足すことはこの決定で決まっている)、直していればその直しを赤の試験で確かめる。B2-02 の延期の条件(R-01。R の Codex の判断): マージから Z1 まで、main を explicit sync(linux-drm-syncobj-v1)のクライアントに使わない。条件は Z1 で終わる。2.4 の止める点で上げを M4 の始めに回すなら、B2-02 を 928d4a9 の上の patch として先に直すか、条件を延ばすかをユーザーに聞く。(2026-10-09: 直した。B2-02 は Smithay の patch 6、B6-06 は patch 7。赤の試験は `app::in_flight::tests::superseded` の 4 本と `app::dnd::tests::a_drag_from_another_window_of_the_presser_is_refused`。R-01 の条件は終わった)
  - drm-ffi の写し(`third_party/drm-ffi`。B3-01、B3-02。M2 の波 2b): 新しい rev が drm か drm-ffi の版を動かしたら、新しい版の `.crate` を同じ範囲で写し直して `kokewm.patch` を当て直し、写しの試験(`cargo test --offline -p drm-ffi`)を `check.sh` で通す。upstream が同じ直しを入れていれば、写しと `[patch.crates-io]` の行を消す(`third_party/drm-ffi/README.md` の外し方)。Z1 だけでなく、Smithay か drm を上げるたびに確かめる(2026-10-09、Z1: cf43a02 は drm と drm-ffi の版を動かさず、写しは 0.9.1 のまま)。B3-07 の `card.rs` の count_modes の扱いも、版が動けば確かめ直す(上の「読み直すこと」)。
- **Z2**(デバイスロスト):
  - L3: `mark_lost` の後、空きのスロットがあってもなくても `begin_submission` が `DeviceLost`(B1-07)。(2026-10-09、Z2 の最初の波: `device::gpu_tests::mark_lost_reports_the_loss_without_blocking` が `completed` と `begin_submission` の `DeviceLost` を見る。世代をまたぐ確かめは作り直しの波)ロストの後と世代をまたいで `<GpuDevice as CompletionSource>::completed` を確かめ直す(B1-05)。
  - 古い `Rc<DeviceShared>` を持つもの(`Image`、`Pipeline`、`StagedUpload`、koke-render の `PendingUploads` とキャッシュ、Smithay の surface の `textures`)を世代で捨て、作り直し 100 回で古い `DeviceShared` が落ちることを台帳で見る。ロストの検出は入れ子(`SubmitError::FenceExport(GpuError::DeviceLost)` など)も拾う。型を消した texture に `Rc` 系を入れるなら、スレッドをまたがないことを監査する(B1 の Codex の注)。
  - 世代の違う `VkTexture` を使うと、未定義の振る舞いでなく `StaleDevice` か作り直しになる。同じ `ContextId` のまま実体の消えた `VkTexture` は、再 import か型つきの誤り(Smithay は Occupied の項目を再 import しないので vk_smithay の側で。B2 の Codex の注)。
  - 最初の手順で、フリップの事象をその commit より前の印で照らす規則(`queued_at`。realtime の印は単調時計に直す)を入れる。作り直しと起床をまたいだ遅れた事象が、次のフレームを片付けない(L3 `the_late_event_of_an_abandoned_flip_stamped_after_the_abandon_does_not_complete_the_next_frame`、L2 `a_vblank_stamped_before_the_pending_frame_was_queued_does_not_complete_it`。B3-06、B7-01)。残る穴(commit の直後の区間、suspend をまたいで次のフレームより後に済むフリップ)を commit の世代の照合で閉じるかは、そのときにユーザーに聞く(B3-UD5。R3 で前提がほぼ消える)。
  - 古い VkDevice の completion の callback が、新しいデバイスの状態に戻らない(世代で捨てる。B3 の Codex の注)。
  - (2026-10-09、作り直しの波で上の 4 つを閉じた) B1-05: koke-gpu の `a_successor_completes_every_point_the_lost_device_handed_out`(A2)が、ロストの後と次の世代で `completed` を見る。古い `DeviceShared` の持ち主: koke-gpu の 100 世代(A3)と TTY の 100 回の作り直し(B12)で `gpu.devices` が毎回 1。Smithay の表は `VkTexture` の弱いハンドル(A6)と patch 8(A10、B9、B10、B12)。表の違う `VkTexture` は `VkSmithayError::StaleTexture` で、何も描かない(A5、A7)。古い completion の callback は、登録の token を外し、世代を見て捨てる(B7c)。作り直しの後の最初の vblank はふつうロストの前のフレームのフリップで、見張りは `from` より後の点のフリップだけを数える(B3)。
  - 作り直しの後、ネストの presenter のバッファ(作り直しの前の BO)を新しい装置が書くとき、古い装置の pending を待たずに済む(ロスト済み。B10-01)。
  - `kokectl debug gpu-lost` は IPC の同じループを通る。B5-01 の予算(M2 の波 1)の上に作る。
- **Z4**(shm を staging へ直接):
  - 作り直しても、upload の矩形の正規化と koke-gpu の重なりの検査を残す。L3: 重なる damage が互いに素な region になり、staging は buffer の大きさ以下(B1-02)。
  - 寸法と予算の検査はプールを読む前(B2-01 の GPU の試験を引き継ぐ)。staging の確保の失敗は回収できる誤り。1 行あたり `width × bpp` だけを写して stride の増幅をなくす(幅 1、高さ 16384、stride 131068 のバッファの staging は 16384 × 4 バイト。B2-01)。
- **Z7**(契約 v2 の設計): ホストが答えと一緒に送る付随の命令(B9-01 と B6-03 の残り)。今の意味(ホスト自身の命令として当たり、答えが期限を過ぎて捨てられても、kokeWM の打鍵の規則が activation を止めても当たる)は ADR-018 の Codex の見直しの追記の 3 に書いた(ユーザーの決定、2026-10-08。B9-UD1 の (a))。v2 で、答えに命令を持たせて一緒に当てるか捨てるか、捨てた答えをホストに知らせるか、M4 の群で activation の付随の命令をなくすかを決める。種類の違う答えは代わりの答えにする規則(B9-02。M2 の波 2。ADR-018 の追記の 2)を v2 でも保つ。(2026-10-09: 案を ADR-022 の決定 20 に書いた)
- **Z11**: M2 の Codex の見直しで写した `third_party/drm-ffi`(drm-ffi 0.9.1 と kokeWM の patch。MIT。unsafe は kokeWM の crate の外。ADR-002 と ADR-007 の追記)を、ライセンスの検査と表に入れる(`third_party/smithay` と同じ扱い)。
- **Z12**(試験の基盤):
  - (2026-10-09、波 1b: 下の 6 つとも入れた。結果は各項の終わり)
  - 門の環境(B10-06): 新しい `scripts/gate-env.sh` を、`check.sh`、`check-cs.sh`、`check-gpu.sh` の capped の行のすぐ後に source する(`check-gpu.sh` では被験体のビルドと `tty-run.sh --build-id` より前)。`XDG_RUNTIME_DIR` を `target/gate-run`(0700。`target/` 自体や `target/e2e-rt` の親にしない)に、`DBUS_SESSION_BUS_ADDRESS` をその下の誰も listen しない `bus` に向け、`WAYLAND_DISPLAY`、`WAYLAND_SOCKET`、`DISPLAY` を外す。HOME は残す(rustup の proxy、`~/.cargo`、`~/.nuget/packages` をオフラインの門が読む。B10-UD3)。L0: `the_gates_run_with_a_runtime_dir_and_a_session_bus_of_their_own`、`each_gate_sets_the_gate_env_right_after_its_memory_cap`。(済み。e2e の crate の `gate_scripts`。`check-gpu.sh` の `common` からセッションバスを外す `-u` を除き、門の環境の誰も listen しないアドレスが届くようにした)
  - `desktop-fingerprint.sh` に足すバスの事実(6.4)も、答えなければ 2(B10-08 の規則)。(済み。`an_answer_about_a_screen_sharing_name_out_of_form_fails_the_run`)
  - `Sandbox::check` に足す検査は、symlink を見る `contains`(B10-11。M2 の波 2)を使う。(済み。`DBUS_SYSTEM_BUS_ADDRESS` は Sandbox のものと同じこと、`PIPEWIRE_REMOTE` と `PIPEWIRE_RUNTIME_DIR` は `contains`。M3 の Codex の見直しの C3-03 で `PIPEWIRE_CONFIG_DIR` も `contains`)
  - 2 秒の fence の待ちは `wait_blocking` の期限に頼る(B1-08 で、割り込みで延びない)。(済み。`koke_gpu::testing::FENCE_WAIT`。`GpuTestEnv` の timeline の待ちも同じ上限。赤は 10 秒で落ちた GPU の試験 `a_fence_that_never_signals_fails_the_test_within_2_s`)
  - クライアントの group の後片付け(R-03。B10-05 の残り): `tty-run.sh`、`nested-run.sh`、`u4-session.sh` は、ログの数の PID を PGID とみなし、スクリプトのセッションの中のもの(`pgrep -s 0 -g`)だけに TERM と KILL を送る。同じセッションの中で PID が一巡して別のプロセスが同じ PGID を取ると、無関係な group に届く(Codex の評価: 機構は確か、起きるのはごくまれ)。後片付けを、起動のときに開いた pidfd か、実行ごと / クライアントごとの cgroup(`cgroup.kill`)を持つ Rust の側(kokewm か試験の道具)へ移し、スクリプトの `kill -- "-$pgid"` を消す(start time や nonce の照合だけでは、照合から signal までの再利用の競りが残る)。赤の試験: signal の宛先を抽象にした偽の reaper に、終わらせるクライアントと、同じ数の PID / PGID を持つ別のものを登録し、後片付けが別のものに TERM も KILL も送らない(今の数の PGID の形では赤)。(済み。被験体の `kokewm --reap-leftovers REPORT -- COMMAND`(kokewm-core の `reap`): child subreaper として kokewm の孤児を引き取り、刈っていない自分の子だけを pidfd で TERM、2 秒後に KILL する。3 つのスクリプトの `end_leftover_clients` と `kill -- "-$pgid"` を消した。赤は 2 つ: 今のスクリプトの `end_leftover_clients` が、記録した数を取り直した同じセッションの別のプロセスに TERM と KILL を送ること(本物の sleep)と、偽の子の表の `a_process_that_took_a_leftovers_number_is_never_signalled`。cgroup は、TTY の kokewm を logind のセッションの scope から出すと seat を取れなくなりうるので採らなかった。ADR-020 の追記 M3-0 の Z12)
  - デスクトップの CRTC の割り当ての門(B。M2 のマージの前の TTY のセッションで Wayfire が壊れた件。`docs/design/m2-codex-review.md` の 14 章の 4、`docs/research/evidence/m2-premerge/README.md`): wlroots 0.19 以降(upstream の 0f255b46 から)は、VT の pause で CRTC を切れないとコネクタの CRTC の記録を残し、resume でカーネルの割り当てを読み直さない。テキストの VT の fbcon や別のマスターが割り当てを入れ替えると、デスクトップの commit はどれも EINVAL になり、戻らない。`tty-run.sh` に、デスクトップとの往復のある実行(s6-vt-auto、s6-vt-bind、s5-desk、hdr-roundtrip と、S7a、S7 で足す往復)の前の門「デスクトップが VT の切り替えから戻れる」を足す。デスクトップの記録は `journalctl _COMM=wayfire` の最後の「Disabling seat」の後の「connector X: Failed to disable CRTC N」の行、カーネルの割り当てはこのセッションの最も新しい `kokewm.log` の起動の行 `connector name=X … current_crtc=Some(N)`(s5a-check が先に回る)。違いがあれば、「wlroots 0.19 以降は VT の切り替えをまたいで CRTC を持ち越す。セッションの前にデスクトップからログアウトしてログインし直す(か起動し直す)」で FAIL にする。kokeWM が終わった後のデスクトップへの戻りも fbcon を通るので、kokeWM の中では直せず、この門が守る。赤の試験(`crates/kokewm/tests/e2e/tty_run_script.rs`): 偽の `journalctl` を PATH の先に置き、10-08 の行(「Disabling seat」の後に DP-2 269、HDMI-A-2 387、DP-4 151)と、DP-2 `Some(151)`、HDMI-A-2 `Some(269)`、DP-4 `Some(387)` の `kokewm.log` で、DP-2 の 269 ≠ 151 を名指す FAIL(今は門がないので赤)。10-07 の行(151/269/387)では ok。(済み。`desktop_routing_gate`。往復の実行は roundtrip、hdr-roundtrip、s5a-60hz、s5a-144hz、s5-desk、s6-vt-auto、s6-vt-bind(`round_trips`)。カーネルの割り当ては、この呼び出しの最も新しい kokewm.log(s5a-check のような確かめの実行が先。なければ FAIL)。ジャーナルは `journalctl -b -o cat _COMM=wayfire --grep …` を読むだけ。ADR-016 の追記 M3-0 の Z12)あわせて、7.0 と 7.2、12 章の「VT2」「Ctrl+Alt+F2」は、A(マージの前の `find_desktop_vt` の直し)の後の `tty-run.sh` が示すデスクトップの VT に読み替える(2026-10-08 のデスクトップは VT4)。
- **M3-0 でユーザーと決めること**(M2 のマージの前のセッションから。12 章の 1–12 の外): D。kokeWM が自分で始める VT の切り替え(往復のタイマと `BackendControl::switch_vt`)の前に、まだマスターのうちに、すべてのコネクタを CRTC から外す 1 つの commit(CRTC_ID 0、ACTIVE 0、MODE_ID 0。Smithay の `DrmDevice::reset_state`)を出すか。切り替えが失敗したか、約 1 秒 pause が来なければ、activation と同じく reset と描き直しで戻す。得: kokeWM から wlroots 0.19 以降のデスクトップへ直に渡す引き継ぎが、デスクトップの古い記録(kokeWM が動く間の hotplug で変わったものなど)に強くなる。損: 黒が早く出ることと、切り替えが起きないときの戻しの道。テキストの VT、SysRq、logind の切り替えを通る道には効かない(そちらは B が守る)。入れるなら ADR-016 決定 7 の追記と、FakeKms / FakeVt の赤の試験(往復のタイマでも `BackendControl::switch_vt` でも `SwitchVt` の直前に外しの commit があり、切り替えの失敗では head が reset と描き直しで戻ってフレームが続く)。
- **Z16**: 上の表。B3-05 の赤の試験が条件。

### M3: キャプチャ(C)、toplevel(T)、ポータル(P)、ホットリロード(H)、置き場(K)、持ち越し(R)

| ID | 内容 | 週 | 主なテスト |
|---|---|---|---|
| C0 | カーソルをシーンの外へ(3 の 10): カーソルの FP16 のタイル(写し、source-over、タイルを読む encode の変種)、DrmCompositor にダメージだけのカーソルの要素 | 1–1.25 | L3: SDR と HDR で M2 と ±1 コード、カーソルだけの動きでシーンの再描画がカーソルの矩形だけ、メタデータのキャプチャに写らない。**済み(2026-10-10、M3 の波 2)**: `koke-render::cursor::CursorTile`(`SceneBuffer` の中。辺を 64 の倍数に切り上げ、census は CompositorTexture)、`Pass::Cursor`(encode のダメージがカーソルの矩形に触れるときだけ。シーンの TextureReplace の写しの上に source-over)、同じ `encode.frag` の push の 64 バイト目に `ivec2 origin`(層と pipeline は変えない。B8-03 もそのまま)、ダメージだけの `CursorElement` と `CursorOps`(`begin_cursor` / `end_cursor`)。L2 のカーソルだけの動き、L3 の SDR、HDR、回した出力で M2 と ±1、シーンに届かないこと、作り直しのタイル(ADR-021)、費用(A770、4K PQ、48 px で約 +0.015 ms)。メタデータのキャプチャに写らない試験は C2 へ(ADR-010 の追記)。ADR-003、009、010、021 の追記 |
| C1 | `ClientCaps` の `CAPTURE`、`TOPLEVEL_LIST`。image-capture-source(output、toplevel)、image-copy-capture のセッションとカーソルのセッション(Smithay) | 1 | L2: global の表、`ClientCaps` のビット、フォーマットの答え。**済み(2026-10-10、M3 の波 2)**: `ClientCaps::{CAPTURE, TOPLEVEL_LIST}`(`ORDINARY` に入る)、`app::capture`(output、toplevel、カーソルのセッション。答えは shm の 4 形式だけで DMA-BUF は C2。消えたソースは stopped)、フレームは C2 まで `Unknown` で失敗(セッションは生かす)、census `capture.sessions`。見直しで、カーソルのセッションの 2 度目の `get_capture_session` が kokeWM を panic させるのを Smithay の patch 9(duplicate_session のプロトコルエラー)で直した。**patch 9 は CP-M3-1a でユーザーの承認を待つ**。security-context で見えない試験は R4 へ。ADR-010、020、005 の追記 |
| C2 | エンジン: 相乗り、capture-only、`CaptureHistory`、読み手の fence、`BufferRing`、`FrameSink`、HDR の clip(`OutputColor::Sdr`)、キャプチャの encode のパスの時刻。GPU から shm への非同期の読み戻し(4.3。`ShmBuffer::write_rows`、台帳 `capture.readback`)。ロストの間のキャプチャ(飛んでいたフレームを failed、`BufferRing` とオフスクリーンを新しい世代で作り直す) | 2.25–2.75 | L0: 期限と履歴。L2: 1000 回で台帳、キャプチャ中のロスト 100 回。L3: ゴールデン、ダメージ、clip、読み戻しの中身の一致、キャプチャ中のロスト 10 回。**済み(2026-10-10、M3 の波 3 の後半)**: 純粋な `capture`(`CaptureScheduler`、シーンの点で数える `CaptureHistory`(ADR-010 決定 9 の DamageRing の案を改めた。J-464)、`BufferRing`(P5 まで L0 だけ)、`FrameSink`)、koke-render の複数の描き先と capture-only(`Renderer::encode_scene`、`FrameRecorder::finish_with`、カーソルのトークン `CursorDraw`。capture-only はカーソルのパスを回さずタイルを読む。J-465)、`Pass::Capture` と統計の行の `gpu_capture=`、`vk_smithay` の dmabuf の描き先(読み手の fence を GPU で待つ)と shm のセッション専用の画像と同じ submit の読み戻し(`ShmBuffer::write_rows`)、出力の継ぎ目の `CaptureView` と `FrameOutcome::Captured`(凍った継ぎ目の変更。統合で受けた。J-484)、`app::capture` の `CopySink`(出力の源のフレームを届ける。DMA-BUF の制約、HDR の clip を数えセッションごとに 1 回 WARN)、ロストでは描いたフレームを `unknown` にし待ちのフレームは乗り直す、CP-M3-1a の D3-03(headless の保留のフリップを作り直しで捨てる。J-475)、台帳 `capture.frames`、`capture.buffers`、`capture.readback`、`gpu.image.capture`。L0、L2(1000 回、ロスト 100 回)、L3(ゴールデン、clip、カーソルの規則、ロスト 10 回、D3-03)、e2e `headless::headless_capture`(grim。smoke の段)。ADR-010 の追記 M3 の C2 と ADR-003、005、011、013、014、021 の追記。判断は J-464–J-482。**残り**: カーソルのセッションの絵(波 4)と窓の源(C3)。どちらも今は `unknown` で失敗し、理由を名指す WARN。IPC の数と INFO(C4)。`BufferRing` の利用、間隔のシンクと `CaptureScheduler::next_deadline` のタイマ、xdpw の e2e(P5)。相乗りのフレームの presented は描いた時刻で、決定 10 の目標の提示時刻でない。`present` が誤りのとき `capture_rest` の点を落とす(遅れだけ。J-480)。「キャプチャ中は直接スキャンアウトしない」の試験は M5a (2026-10-10、波 4)**カーソルのセッションの絵は済み**: 大きさは今のカーソルの絵(`State::cursor_capture`: テーマの絵は源のスケールの絵、クライアントの cursor surface は木の外接 × スケール、隠れていればテーマの大きさの正方形)、フレームは絵だけをオフスクリーンに描く(`CursorMode::Metadata`、ドラッグのアイコンなし)、ループごとに hotspot、位置(transform の後。J-505)の順に告げ、源の外では leave、カーソルのキャッシュはセッションの大きさも残す。L2 と L3 `a_cursor_capture_shows_the_cursors_image`。窓の源は C3、IPC の数と INFO は C4、`BufferRing` の利用と間隔のシンクと `next_deadline` のタイマは P5 で済んだ。判断は J-497、J-499、J-504–J-506 |
| C3 | 窓のソース: オフスクリーン、スケールの固定、隠れた窓と最小化した窓、popup、キャプチャの時計で frame callback とバリア(3 の 12) | 1.25–1.75 | L2: 隠れた窓をキャプチャ中は callback が interval ごと、止めたら約 1 Hz。L3: 別の workspace の窓、出力をまたいでも大きさが同じ。e2e: `nested_capture_toplevel` で別の workspace の窓を 60 fps、クライアントの commit が 55 回/秒以上、seq の抜け 0 **済み(2026-10-10、M3 の波 4)**: koke-render の出力の描き先のないフレーム(`Renderer::offscreen_frame`。`FrameRecorder` の描き先は `Option`)と vk_smithay の `VkFramebuffer::offscreen`、`app::capture::Offscreens`(`Runtime` が持ち、セッションの `OffscreenKey` を弱く引く。FP16 の `OutputScene`、Smithay の `OutputDamageTracker`、`OverlayCache`。年齢はシーンが分かれば 1、clear は透明)、`elements::overlay::capture_elements`(窓は popup つき、幾何の角をオフスクリーンの角に、kokeWM の飾りなし、始めに固定したスケール)、3 つのバックエンドが出力を描いた後の `Runtime::draw_offscreen_captures`(最初のフレームは強制、後は `Capture::changes` が動いたときだけ)、別の workspace の窓と最小化した窓、ロストでオフスクリーンを落とす、台帳 `capture.offscreens`、どの出力にも見えない窓の窓ごとのキャプチャの時計(`Pacer::Capture`。止めれば約 1 Hz に戻る)。L1、L2、L3(隠れた窓、別のスケールの出力で同じ大きさ、ロスト)、e2e `headless::headless_capture_toplevel`(最小化した窓、commit が毎秒 55 以上、取ったフレームの番号に抜けなし。煙の段。計画の `nested_capture_toplevel` の代わり。J-500)。ADR-010 の追記 M3 の C3 と C4、ADR-003、005、019、021 の追記。判断は J-492–J-500、J-503。**残り**: toplevel のセッションの埋め込みのカーソル(J-495)、どこかの変化でキャプチャ中のどの窓の要素も組み直す費用(J-494)、求めと描画の間の大きさの変化の競りの試験、M4 の `SizeClassPool` への置き換え。P6a の窓の撮りを C3 の源につなぐこと(J-553。P5 の窓のキャストは CP-M3-2 の直し F2 でつないだ) |
| C4 | 数を IPC へ(`kokectl debug capture`。今のセッションの一覧)、開始と終わりの INFO(pid と exe。題は書かない)、印の値(任意。waybar の custom の module が読める) | 0.35 | L2 **済み(2026-10-10、M3 の波 4)**: `kokectl debug capture`(koke-ipc の `Request::DebugCapture`、`reply::Captures`: セッションごとに番号、源、対象、シンク、pid、exe、カーソル、大きさ、道、間隔、届けた数、取りこぼし、遅れ、HDR の clip と、`buffer_bytes`。題は出さない)、始めと終わりの INFO(`capture session started` / `ended`。`LoggedSession` の Drop で、どの終わり方でも 1 行)、`GpuTime::Measured.capture_ns` と kokectl のキャプチャの行(契約の版は 1 のまま)、キャプチャだけを encode した出力の submit も debug frames に(3 つのバックエンド)。L2、L3、e2e(`headless_capture_toplevel` が debug capture のこのプロセスの pid と題のないことを見る)。ADR-020 の追記 M3 の C4。判断は J-501、J-502。**残り**: 印の値(任意)、キャプチャ中の出力の取りこぼしの数、P5 のキャストは debug capture にまだ出ない |
| T1 | `wm::export`、ext-foreign-toplevel-list、`kokectl debug toplevels [--focused]`(ID と app_id だけ。題は出さない。`grim -T` のバインドが使う) | 0.6–0.85 | L0: ID を再利用しない、差分。L2: 一覧と事象。**済み(2026-10-10、M3 の波 2)**: `wm::export`(`ExportId` は map ごとで使い回さない。`diff` は消えたものが先)、`app::toplevel_list`(識別子は `GGGGGGGG.N`。`done` は題か app_id が変わったときだけ)、`State::refresh_published` をループの 1 回に 1 回、koke-ipc の `DebugToplevels` と `kokectl debug toplevels [--focused]`(フォーカスがなければ not_found で終了コード 1)。L0 と L2。ADR-010 の追記 |
| P1 | xdpw の経路: `data/kokewm-portals-wlr.conf` の見本、xdpw の設定の見本(ピッカーは wofi か slurp)、e2e | 0.5 | e2e: xdpw + 専用の PipeWire の読み手で seq の抜けが 0。**見本は済み(2026-10-10、M3 の波 2)**: `data/kokewm-portals-wlr.conf`(`default=kde`、ScreenCast と Screenshot を wlr)、`data/xdg-desktop-portal-wlr.conf`(`~/.config/xdg-desktop-portal-wlr/kokeWM` に入れる。ピッカーは wofi の dmenu、slurp は注釈の代わり)、`data/kokewm-portals.conf` の注釈。oracle の試験 `portal_samples`。e2e `nested_xdpw_screencast` は C2 を待つ(波 3)。ADR-020 の追記 (2026-10-10、波 4)e2e `nested_xdpw::nested_xdpw_screencast` を書いた(headless sway の中のネストの kokewm、xdpw 0.8.4 と xdg-desktop-portal 1.22.1 を Sandbox のバスと PipeWire で、chooser なし、読み手は seq の抜け 0 と 60 フレーム以上。sway と portal の一式が要るので煙でなく全部の段、`#[ignore]`。J-526)。統合の全部の段の最初の回では、試験が kokewm に `--backend nested` を渡しておらず READY の前に終わった(作業者は ignored の試験を回せなかった)。引数を足し、回し直して通った(赤は git の外の `target/m3/wave4/red/integ-nested-xdpw-backend/`。J-554)。**P1 は済み** |
| P2 | `koke-dbus`: スレッド、`mutter` と `logind` のモジュール、`MutterBackend` と `Reply<T>`、逆向きの `MutterHandle`、`DO_NOT_QUEUE` と `Ready`、面の設定、期限、偽の `MutterBackend` | 0.75–1 | L0: 期限、名前が取れないときに面を外す、アドレスがないときに出さない。専用のバスの統合。**済み(2026-10-10、M3 の波 3 の前半。logind のモジュールは R3)**: 新しい adapter の crate `koke-dbus`(zbus は crate の中だけ。公開の API に zbus の型も誤りも出さない)。`BusAddress::parse`(絶対パスの `unix:path=` の 1 つだけ)、`DbusConfig::new(session, faces)`(答えの期限 2 秒)、`Face`/`Faces`(4.4 の名前の順。今は DisplayConfig だけ)、`DbusService::start`(専用のスレッド `koke-dbus`、async-io の `block_on`、zbus の executor も同じスレッド。tokio なし。Drop で join して名前を返す)、`publish`(DO_NOT_QUEUE。取れない面だけを外して WARN と `NameLost`。最後に `Ready`。アドレスがない、面がない、バスに届かない(接続 5 秒)ときは何も出さずすぐ `Ready`)、`MutterBackend`(型つきの問い)と `Reply<T>`(期限で TimedOut、落ちた答えは Failed)、`MutterHandle::monitors_changed`(止まらない送り)、feature `testing`(製品のビルドでは断る)。app: `app::portal`(`dbus_config`: `[portal] mutter` が勝ち、書かなければ TTY で出しネストと headless で出さない。アドレスは `DBUS_SESSION_BUS_ADDRESS`)、`PortalBackend`(calloop の channel でメインのループへ)、`Runtime::start_services(…, SessionKind)`(面を出すときサービスは `Ready` か 2 秒まで待つ)、kokewm の `key_cap` で `zbus` を debug まで(3 の 51)。L0 25(koke-dbus)、L2 と専用のバスの統合 2(`PrivateBus` と zbus の blocking の client)。ADR-024 の草案、ADR-007 と ADR-020 の追記。判断は J-302–J-322。開いた項: `Ready` の待ちの自動の試験(J-321)。TTY のセッションは既定で `org.gnome.Mutter.DisplayConfig` をセッションバスに取る(tty-run.sh は実行ごとに専用のバス。S7a と S7 のログインの本物のバスでは取るので、`[portal] mutter = false` で切れる。7.0) |
| P3 | DisplayConfig(GetCurrentState、MonitorsChanged。Apply は断る) | 0.5 | ID が EDID から安定、出力の増減。**済み(2026-10-10、M3 の波 3 の前半)**: 読むだけの DisplayConfig(`koke-dbus/src/mutter/display_config.rs`。X5 の記録から自前の zbus の定義で書いた。mutter の XML は写していない)。`GetCurrentState`(mode は `WxH@Hz`、transform は wl_output の番号、layout-mode 1)、`ApplyMonitorsConfig` は NotSupported、性質は読むだけ。monitor の id は EDID の (connector、make、model、serial) で、出力の id やコネクタが変わっても同じ。`MonitorsChanged` と serial(koke-dbus が持つ)は出力の追加、取り除き、`outputs_changed` のたび。判断は J-311–J-313、J-322 |
| P4 | Introspect(GetWindows、windows-changed)、ServiceChannel(`PORTAL_DIALOG` の接続)、呼び手の検査(3 の 46) | 0.5 | `wm::export` と同じ一覧。L2: portal の backend 以外は `AccessDenied`。**済み(2026-10-10、M3 の波 3 の後半)**: koke-dbus の `org.gnome.Shell.Introspect`(`GetWindows` は `wm::export` の一覧を ExportId で。`sandboxed-app-id` は sandbox のときだけ、client-type はいつも 0。`WindowsChanged`、`AnimationsEnabled`、`ScreenSize`、version 3。`GetRunningApplications` は出さない)と `org.gnome.Mutter.ServiceChannel`(`OpenWaylandServiceConnection(1)` で `ORDINARY \| PORTAL_DIALOG` の接続の fd)。呼び手の検査 `caller::require_portal_backend`(`GetWindows` のたびに `GetNameOwner` で portal の backend の unique name と比べ、ほかは `AccessDenied`。性質は誰にでも答える)。ServiceChannel は呼び手を見ない(xdp-gnome は名前を取る前に開く。J-416)。L0 と、専用のバスの L2(backend だけが見える、前の持ち主も断る、`WindowsChanged`、fd が使える)。ADR-024 決定 9–11、ADR-010 と ADR-020 の追記。判断は J-416–J-421、J-432。**残り**: `PORTAL_DIALOG` は印だけで、portal のダイアログを上に保つ積み方はない(J-421)。P5 と P6a のメソッドも `require_portal_backend` を呼ぶ。`PORTAL_DIALOG` に特権を持たせるときに、ServiceChannel が呼び手を見ないこと(`--socket=session-bus` の flatpak は sandbox でない接続を得る)を見直す (2026-10-10、波 4)`PORTAL_DIALOG` の窓を上に保つ積み方を入れた(`ClientFacts::above`、`Stack::keep_above` と `regroup`: 上に保つ窓を含む家族を兄弟の前に。ポリシーの契約は変えない。ADR-024 決定 18、J-540)。`require_portal_backend` は P5 の `CreateSession` と P6a のすべてのメソッドも呼ぶ。残るのは ServiceChannel が呼び手を見ないことの見直し(`PORTAL_DIALOG` に特権を持たせるとき) |
| P5 | ScreenCast v4、`koke-pipewire`(DONT_FIXATE、修飾子の順、memfd、メタデータ、500 ms の送り直し、交渉の debounce、`spa_fill` の unsafe)、ロストの後の PipeWire のバッファの作り直しと再交渉 | 1.75–2.5 | e2e: D-Bus を直接呼び 4K@60 を 10 分で seq の抜け 0(全部の段)。L2: 再交渉、停止、ロストで台帳 **済み(2026-10-10、M3 の波 4)**: 新しい adapter の crate `koke-pipewire`(app が名指すソケットにだけ絶対のパスでつなぎ、app のループで回りスレッドを起こさない。DONT_FIXATE で修飾子を producer に任せ、4_TILED と LINEAR を CCS の前に、次に memfd。消費者が開けたままならストリームが申し出の順に 1 つずつ試して固める(J-529)。メモリは app の `BufferAllocator`。フレームごとに seq、時刻、ダメージ(16 矩形、超えれば外接)、transform。大きさの debounce(100 ms、最大 500 ms)と `recycle()`。生のバッファは監査の `spa_fill` だけ。feature `testing` の読み手)、koke-dbus の `org.gnome.Mutter.ScreenCast`(API v4。`CreateSession` は portal の backend だけ、セッションは作った unique name だけに答え、持ち主が去れば閉じる、`Start` はノードができてから答え、期限切れのキャストは止める)、kokewm-core の `app::screencast`(キャストごとの PipeWire のストリーム、C2 の `BufferRing` の上の `CastSink`、GBM の dmabuf と `pwrite` の memfd、消費者の間隔で歩む、3 つのバックエンドの `capture_timer`、ロストで描いたフレームを捨てて全面と再交渉、台帳 `screencast.casts` と `screencast.buffers`、PipeWire を名指したときだけ面を出す。ADR-024 決定 14)、スケジューラの 2 つの直し(4 分の 1 間隔早いフレームは時間どおり、描く前の変化の知らせ)、`check-deps.sh` の既定の remote の検査。L0、L2(再交渉、停止、ロスト 100 回で台帳)、e2e `screencast::headless_mutter_screencast`(煙。memfd と dmabuf を 3 秒ずつ、180 のうち 179、seq の抜けなし)と `headless_mutter_screencast_4k60`(全部の段、10 分。計画の `nested_mutter_screencast_4k60` の代わり。J-525)。見直しが 4 つの欠陥を赤から直した(drop の順の use-after-free、修飾子の順、memfd の後の dmabuf の配置、期限切れの `Start` のキャスト)。ADR-024 決定 13、14、ADR-005、007、010、014、021 の追記。判断は J-508–J-532、J-547。統合の全部の段で `headless_mutter_screencast_4k60` は 600 秒、seq の抜けなく通った(J-552)。**CP-M3-2 の直し(F2 の束、2026-10-10)**: 窓のキャスト(`RecordWindow` の窓を C3 のオフスクリーンに描く。隠れた窓と最小化した窓も、キャストの間隔の frame callback、窓の消滅で終わり、大きさの変化で出し直す)と、メタデータのモードのカーソル(`SPA_META_Cursor` に hotspot の位置と hotspot、変わったときだけカーソルのセッションの絵を RGBA で)を入れ、J-553 の P5 の 2 つを閉じた。試験の読み手が pts、damage、transform、カーソル、画素の標本を読み、e2e は damage が変わった画素を覆うこと、LINEAR の dmabuf の画素も見る(LINEAR の dmabuf に写せる印、修飾子 1 つでも producer が決める直しを足した)。煙に `headless_mutter_window_screencast`、全部の段に `nested_xdp_gnome_window_cast`(推測したダイアログのキーは統合の全部の段の最初の回で落ち、直した後の 2 回目で通った。J-636)。ADR-007、010、014、024 の追記。判断は J-609–J-628。**残り**: PipeWire の explicit sync、ADR-014 の `spa_fill` の計画の試験(面の数と `n_datas` の違い、開始と停止を繰り返した fd、mutation)、本物のロストのキャストの L3 と e2e、debug capture のキャストの数(C4)、CCS の aux の面の chunk の大きさ、全部の L2 のキャストを valgrind で見ていないこと |
| P6a | Shell.Screenshot: Screenshot、ScreenshotArea、ScreenshotWindow を作る。FlashArea は何もせず成功。InteractiveScreenshot、PickColor、SelectArea は M6 まで NotSupported。書き込みは 3 の 46 | 0.25 | e2e: PNG のゴールデン(読むのは dev の依存の png)。L1: 上書きしない、symlink を断る **済み(2026-10-10、M3 の波 4)**: koke-dbus の `org.gnome.Shell.Screenshot`(すべてのメソッドが `require_portal_backend`、`ShotName` は裸の名前だけ、失敗は D-Bus の誤り、期限は max(10 秒, 答えの期限)、`FlashArea` は何もせず成功、`InteractiveScreenshot`、`PickColor`、`SelectArea` は `NotSupported`)、kokewm-core の `app::screenshot`(出力ごとに合成器のメモリ `CaptureDest::Host` への強制のキャプチャ、最大のスケールで最も近い画素で組み、撮りごとのスレッドで 8 bit RGB の PNG を `O_CREAT|O_EXCL|O_NOFOLLOW`、0600 でピクチャのディレクトリか HOME に。ロストで乗り直す)。L1、L2、L3(`a_screenshot_shows_what_each_output_shows`)、e2e `nested_shell_screenshot_golden`(画素ごとのゴールデン)と `nested_screenshot_portal`(xdp と xdp-gnome を通した非 interactive の撮り)。ADR-024 決定 15、16、ADR-007、010 の追記。判断は J-535–J-538。**残り**: 窓の撮りは画面の切り抜き(重なるものも写る。C3 のオフスクリーンに替える。J-553)、時間切れの撮りもファイルを書きうる、終わりで書きかけのファイルが残りうる |
| P6b | org.freedesktop.ScreenSaver → idle-inhibit | 0.25 | L2 **済み(2026-10-10、M3 の波 4)**: koke-dbus の `org.freedesktop.ScreenSaver`(`/org/freedesktop/ScreenSaver` と `/ScreenSaver`。`Inhibit` と `UnInhibit` だけ、cookie は取った接続だけが放せ、接続が去れば放す)、app は `PortalQuery::IdleInhibited` を見える面の idle-inhibit と同じ抑えに数える(`app/idle.rs`)。`[portal] mutter` が切り替える。L0、専用のバスの L2。ADR-024 決定 17。判断は J-539。**残り**: D-Bus のスレッドが死んだとき抑えが残りうる、接続ごとの cookie の数に限りがない(GNOME と同じ) |
| P7 | portals.conf の切り替え(`data/kokewm-portals.conf` の ScreenCast と Screenshot を gnome に。Access は gnome に振らない(3 の 16))、restore token(xdg-permission-store の DB は Sandbox の `XDG_DATA_HOME`)、環境の import と portal の起動し直しの順: kokeWM の再起動では xdp-gnome と xdg-desktop-portal の両方を起動し直す(xdp-gnome だけでは、xdg-desktop-portal が起き直った backend の ScreenCast の性質を読み直さず、SelectSources が落ちる。2.2 の 3)。セッションと活性化の環境に `XDG_SESSION_TYPE=wayland` を足す(今の `app::launch` の `SESSION_VARS` にない。ないと xdp-gnome は ScreenCast、Screenshot、Access を出さない。3 の 14)。(2026-10-09 の X5 の結果。2026-10-10 に CP-M3-0 で確定した。12.1 の 5) | 0.25 | e2e: X5 の記録との契約、token で 2 回目にダイアログなし **済み(2026-10-10、M3 の波 4)**: `data/kokewm-portals.conf` は `default=kde` に ScreenCast と Screenshot の gnome(Access は kde のまま)、子と import の環境に `XDG_SESSION_TYPE=wayland`(`SESSION_VARS`、`SESSION_KEYS`)、import した kokeWM は面の `Ready` で xdp-gnome と xdg-desktop-portal の unit を `systemctl --user --no-block stop`(`Imported::restart_portals`)。e2e は Portal の作業の `nested_screenshot_portal` と、統合で書いた `nested_xdp_gnome::nested_xdp_gnome_contract`(X5 の `contract-app.txt` と同じ呼び出しと結果を kokewm の面で)と `nested_portal_restore_token`(2.2 の 3 を各 3 回: アプリの起動し直し(新しい接続)と、kokewm と portal の起動し直しを越えた restore token、ダイアログなし。2 回目の kokewm の起動し直しでは permission store も終え、Sandbox の `flatpak/db/screencast` から読み直す。毎回ファイルが最新の token を持つのを待ち、最後に復元したキャストを seq の抜けなく読む。CP-M3-2 の F3-04 で広げた。J-629)。後の 2 つは全部の段、`#[ignore]`(J-551)。統合の全部の段で、どちらも最初の回で通った(赤はない。振る舞いは P5 と P7 が先に入れていた。J-557)。restore token の試験の赤は、permission store のファイルを消す probe(`target/m3/cp2-fix/red/F3-04/`)を統合の全部の段で見る(J-630)。(2026-10-10、統合)広げた試験は全部の段で通り、probe は `kokewm-restart-2` でダイアログが出て落ちた(J-637)。ADR-024 決定 19、ADR-020 の追記。判断は J-541、J-551。**残り**: S7 の前にユーザーが確かめる既定 2 つ(TTY のセッションが本物のセッションバスで Shell.Screenshot と ScreenSaver を取る、`import_environment` の kokeWM が起動ごとにユーザーの portal を止める)、`[portal] mutter` が切れているときは portal を起動し直さない |
| H1 | ホストの組み替え(4.5): Host、Compiler、Launcher の 3 つ、内蔵の既定、読み手のチャネル、`GenerationalPolicy`(SetBindings、ID、例外)、SDK の公開の型を Wire から切り離す(3 の 50) | 1.5 | xunit: 空のバインドの世代、古い ID は空の答え、n が 65535 を超える世代を断る、投げる見本、SDK の公開 API が Wire の型を出さない。**済み(2026-10-09、M3-0 の波 1b で早めに。C# だけ)**: SDK 自前の不変の公開 API(`IPolicy.Decide` は `Decision(Reply, Along)`。写しはホストの `WireMapping`)、`[PolicyEntry]` と `Create(PolicyContext)`、ソケットを持ってからポリシーを作る(B9-03)、`GenerationalPolicy`、`Koke.Policy.Launcher`。ADR-023 の草案と ADR-022 の追記 M3 の H1 |
| H2 | `PolicyCompiler`: 専用のスレッド、targeting pack、読み込んだアセンブリからの参照、キャッシュの key と置き場、last-good のソースのハッシュ、診断 | 1 | xunit: key の変化、誤りで前の世代、所有者の検査、Sdk の MVID が違う last-good はコンパイルし直す。**済み(2026-10-09、M3-0 の波 1b で早めに)**: `Koke.Policy.Compiler`(Roslyn 5.9.0 をオフラインのキャッシュから。専用のスレッド、targeting pack、内容のハッシュのキャッシュ、診断)。ADR-023 |
| H3 | collectible ALC の世代、Unload の数え、漏れで終了コード 75 | 0.5 | xunit: 見本を読んで Unload し WeakReference が死ぬ。**済み(2026-10-09、M3-0 の波 1b で早めに)**: 世代の差し替えと Unload の数え、漏れと大きくなったホストの終了コード 75(ホストの側だけ。kokeWM の側の写像は H4。ADR-020 の追記)。ADR-023 |
| H4 | 印と見張り(3 の 29、pending の状態の表)、終了コード(0 と 75)、Supervisor の `ExitKind::RestartWanted` と `ServiceSpec` の写像(Rust) | 0.75–1 | xunit と e2e: hang、Exit(0)、stack overflow で GiveUp に届かない。Exit(0) が実行中の印で隔離に届く。RSS の上限で 75 で終わり GiveUp に近づかない。正しい終わりの後の pending を隔離しない。**一部済み(2026-10-10、M3 の波 3 の前半)**: Rust: `ExitKind::RestartWanted`(Eager はすぐ、OnDemand は求められるまで backoff なし、Never は起こさない。10 分に 4 回目から失敗)、`ServiceSpec::exit: fn(ProcessEnd) -> ExitKind`(`ProcessEnd { status, asked }`。`plain_exit` と、ポリシーのホストの `app::policy::remote::host_exit`: 0 は頼んだときだけ Clean、75 は RestartWanted)。C#: 見張り(`Watchdog`。ソースの世代の呼び出しが 100 ms を超えたら隔離して FailFast)、`MarkerRules.Hung`、SIGTERM の handler(合間は正しい終わり、最中は印を変えない。どちらも最後の変更)、75 の終わりはソケットをプロセスの終わりまで持つ。e2e(check-cs.sh の 4)で hang、`Environment.Exit(0)`、stack overflow は失敗 1 回で隔離され GiveUp に届かない、400 MiB のソースで 75 と失敗 0、試用中の終了で隔離しない。ADR-020、ADR-023 の追記。判断は J-323–J-338。**残り**: B5-03 と B5-04(下の「M2 の Codex の見直しから」)と ADR-020 決定 1 を置き換える新しい ADR(10 章)。ADR-020 の追記 M3 の H4 の終了コードの写像は、その ADR に移す。CP-M3-1b で見ること: メモリの上限を差し替えてすぐ超えるソースが隔離されず GiveUp に届く穴、見張りの Create と Load の限界(J-338)、SIGTERM の規則が 3 の 29 の文から外れたこと(J-328)。**残りも済み(2026-10-10、M3 の波 3 の後半)**: B5-04(`app::services`: kokeWM が SIGTERM を送った起動と、きれいでない終わりで起こし直す起動(restart が `Never` でない。75 の `RestartWanted` も含む。J-436)は、leader を刈った後に group へ SIGTERM、`KILL_AFTER` で SIGKILL、50 ms ごとに空かを見て、空になってから監督に exited を伝える(その間の departure は後に回す)。SIGKILL の後さらに grace を過ぎた group は WARN して次を起こす。SIGKILL のタイマは group が空になって外す)、B5-03(`Services::shut_down` が `EndingGroups` を返し、`Runtime::finish` の最後(デバイスを壊した後)に `settle()`: grace、SIGKILL、1 秒。プログラムと `--run` は SIGTERM だけ)、ADR-026(ADR-020 決定 1 を置き換える草案。終了コードの写像を移した)。CP-M3-1b で見ることとして送った 3 つは決めた: 差し替えでメモリの上限を超えさせた試用中のソースは隔離して 75(J-450)、見張りの始まりの限界は 1 秒(`StartLimit`。J-451)、SIGTERM の規則は ADR-023 の決定(追記 M3 の H5 の 8。3 の 29 の文を改めた。J-452)。どれも CP-M3-1b で確かめる。B5-03、B5-04 の L2 と守りの試験は赤から。判断は J-435–J-441、J-450–J-452、J-459–J-461 |
| H5 | `PolicySource`、`StatusReport`、`[policy] source`、`watch`、`notify`、場所の環境変数(3 の 32) | 0.5–0.75 | e2e: `nested_policy_hot_reload`(変数のないホストは `XDG_CONFIG_HOME` の下を読まない)。(2026-10-10、CP-M3-1a の D4-02)起動で `policy/` を写し始めるので、記録のディレクトリごとの錠(`<state>/defaults/.lock` の flock、その下で manifest を読み直す)を足す。今は 2 つの kokeWM が同じ状態のディレクトリで競うと、互いの pristine と manifest の更新を失いうる。**済み(2026-10-10、M3 の波 3 の後半。波 4 から早めた)**: Rust: `[policy] source = "policy" \| "builtin" \| "none"`、`watch`(既定 true)、`notify`(既定 false)、純粋な `app::policy_host`(実行ファイルは `host`、なければ `<lib>/policy/Koke.Policy.Launcher.dll`。`KOKE_POLICY_STATUS` はいつも、`SOURCE`、`STATE`、`CACHE`、`WATCH`、`NOTIFY` は設定、状態、キャッシュのディレクトリがそろうときだけ)、`ServiceSpec::vars`、ホストの前の `policy/` の写し、D4-02 の錠(`<record>/.lock` の flock、約 2 秒まで試す。J-455)。C#: `PolicySource`(200 ms の debounce、置き換えと symlink の付け替えを追う)、`GenerationFeed.WatchAsync`(保存のたびの組み立て、キャッシュが当たったときの温め)、`IPolicyReport`(状態のファイルと `setsid notify-send`)、Launcher の変数。e2e `nested_policy_hot_reload`(skel の写し、保存で読み直し、壊れた保存が状態のファイルに出る。`--config-dir` だけのホストは `XDG_CONFIG_HOME` の下を読まず、状態とキャッシュに書かない)と check-cs.sh の 4 の監督の e2e。ADR-020 と ADR-023 の追記 M3 の H5。判断は J-442–J-458、J-462、J-463。**残り**: `Koke.Policy.Default` は実行ファイルのままで、M2 のスクリプト(policy-host.sh、tty-run、u4-session)は Default.dll を名指す。e2e はインストールの道(`target/stage`、`--lib-dir`、Launcher の既定の argv。6 章の置き場)をまだ回さない(J-462)。4.5 からの外れを CP-M3-1b で確かめる: `source` を書かず `host` を書いた設定は `"policy"`(J-442)、watch=false でも Compiler を読む(J-446) |
| K2 | skel(`config.toml` の注釈の雛形、`policy/`)、無いときだけ写す(manifest に一度写した記録があれば写し直さない)、manifest と pristine の記録、IDE の csproj の雛形(HintPath で Sdk、Wire、Google.Protobuf)、`target/stage/usr/{share,lib}/kokewm` に組む手順(skel と publish したホスト) | 0.5–0.75 | L1(tempdir): EEXIST の競合、symlink の先、読むだけの先、FIFO を断る、消した policy/ を写し直さない。**済み(2026-10-10、M3 の波 2)**: kokewm-core の `defaults`(`materialize(&Skel, dst, module, &mut Manifest)`。lstat で何かあれば写さない、manifest に写した記録があれば写し直さない、0700 の隠しディレクトリに組んで `renameat2(RENAME_NOREPLACE)`、順は写し → pristine → 置く → manifest(記録のディレクトリも fsync)。skel の FIFO、ソケット、装置、symlink は断る)、`app::defaults`(起動で `config.toml` だけ。`policy/` は H5)、`data/skel/`(`config.toml` の雛形、`skel.toml` の `sdk_api`、`policy/Default.cs`、IDE の `Policy.csproj`)、`scripts/stage.sh`、check-cs.sh の段 7。L1 15 と `app::defaults` 3、雛形の試験 2、xunit 2、e2e の oracle 4。ADR-020、023 の追記 |
| R1 | xdg-foreign v1 と v2 を `core/protocols/xdg_foreign.rs` に自前で(表は 1 つ。Smithay の xdg_foreign をやめる。3 の 41) | 0.5–0.75 | L2: v1 と v2 の handle が同じ表。**済み(2026-10-10、M3 の波 3 の前半)**: `protocols::xdg_foreign`(v1 と v2 の 4 つの global、表は 1 つの `XdgForeign`、trait `XdgForeignHandler`)と `app::xdg_foreign`。Smithay の `XdgForeignState` はやめた。handle は rustix の getrandom の 16 バイトと export の数え(rustix の feature `rand`)。export の取り消しと、export した toplevel が消えたときに import へ `destroyed` を送り、立てた親を終わらせる(Smithay はどちらも送らなかった)。L2 6 つ(4 つの版の組が同じ表、取り消し、親の終わり、census)。ADR-007 の追記。判断は J-343–J-345 |
| R2 | headless のバックエンド(`--backend headless --outputs …`) | 0.75 | e2e: キャプチャの e2e が sway なしで通る。**済み(2026-10-10、M3 の波 2)**: `backend::headless::SyntheticVblanks`(出力ごとの合成の vblank の格子。GPU が終えたフレームだけがその vblank でフリップする)、`output::headless::OffscreenPresenter`(Smithay の `Swapchain`。`shown()` が C2 の読み口)、`app::headless`(`--backend headless --outputs WxH[@HZ][:SCALE],...`、`HEADLESS-n`、kokectl、作り直し)。e2e `headless::headless_serves_clients_on_its_outputs_without_a_host`(smoke の段)。キャプチャの e2e `headless_capture`、読み戻し、`--dump-frames` は C2 へ。ADR-013、006、019 の追記 |
| R3 | logind の delay inhibitor(`koke-dbus::logind`。偽の logind を専用の system bus に) | 0.5 | L2: PrepareForSleep の順。統合。**済み(2026-10-10、M3 の波 3 の後半。波 4 から早めた)**: `koke-dbus::logind`(`SleepEvent::{Preparing(SleepDelay), Resumed}`。`PrepareForSleep` を購読してから `Inhibit("sleep", …, "delay")`、起きた後に取り直す。純粋な順は `LoginManager` の trait の上で L0)。system bus の接続は同じ koke-dbus のスレッド。app の `app::sleep`: 眠る前に点いている出力を DPMS の道で切り、バックエンドが落ち着いたら(TTY は `flips_settled`)か 2 秒(`SETTLE_LIMIT`)で delay を放し、起きたら切った出力を点ける。告げは番号つき。眠りに入る間の入力(電源キーの離し、蓋を閉じる手)は、起きるか 10 秒(`INPUT_HOLD`)まで出力を点けない(見直しが赤から足した。J-433)。`[power] logind`(書かなければ kokeWM 自身のセッションで持ち、ネストと headless で持たない)。アドレスは `DBUS_SYSTEM_BUS_ADDRESS` だけ(3 の 47)。L2 と、偽の logind を専用の system bus に置いた 2 回の眠り。ADR-024 決定 12、ADR-019 の追記 M3 の R3。判断は J-427–J-431、J-433。**残り**: 本物のセッションでは `DBUS_SYSTEM_BUS_ADDRESS` がないと logind を使わず、`scripts/u4-session.sh` は残す環境からそれを落とす(S7 の前にユーザーが決める)。全部の段の e2e `nested_logind_sleep` は書いていない。TTY の `flips_settled` を実機で見るのは S7 の s7-suspend。`Runtime::portal_message` の `SETTLE_LIMIT` のタイマの配線に直の試験がない。`Inhibit` の答えが飛んでいる間に `DbusService` を落とすと inhibitor の fd が残りうる(ADR-024 の結果) |
| R4 | security-context の global。ext-image-copy-capture、image-capture-source、ext-foreign-toplevel-list を sandbox のクライアントに出さない。sandbox の inhibitor を有効にしない | 0.5 | L2: security-context で見えない、表。**済み(2026-10-10、M3 の波 3 の後半)**: `app::security_context`(Smithay の `SecurityContextState`。`ClientCaps` を u16 にして `SECURITY_CONTEXT` を `ORDINARY` に)。listen のソケットはループの calloop の源で、launcher が close の fd を閉じるまで受け付ける(`Runtime::process_deferred` がランタイムを受け取る)。そのクライアントは `ClientCaps::SANDBOXED`(空)と `ClientSandbox { engine, app_id, instance_id }` で、キャプチャの 3 つ、ext-foreign-toplevel-list、session-lock、data-control、VK、IM、manager 自身を見ない。sandbox の shortcuts の inhibitor は有効にしない(緊急の切り替えでも)。`--exit-when-clients-exit` に数える。testkit の `TestClient::create_security_context`。L2(見えない global、close の後は受け付けない、inhibitor、`sandboxed-app-id`)。ADR-020、ADR-017 の追記。判断は J-422–J-426。**残り**: sandbox のクライアントはまだ `zwlr_layer_shell_v1`、`ext_idle_notifier_v1`、xdg-activation を bind できる(全画面の上掛けと利用者の動きの見張り。ADR-020 の方針として CP-M3-1b で決める。J-434)。全部の段の e2e `nested_security_context` は書いていない |
| R5 | wtype の keymap(3 の 41) | 0.5 | L2: 読み替え、一時の keymap、IM の VK の判定 (a)(c) が変わらない。**済み(2026-10-10、M3 の波 3 の前半で早めに。CP-M3-1b で見る)**: `ClientCaps::ORDINARY` に `VIRTUAL_KEYBOARD`(**ユーザーの承認待ち**。J-339。ADR-020 の追記 M3 の R5)。IM の VK はクライアントの caps で見分け、道は変わらない。ほかの VK は、自前の keymap の各キーの基の keysym を、今の layout の基の段でちょうどそれを打つ seat のいちばん小さい keycode に読み替え、なければ `inject_text_keysyms`(押下で一時の keymap。離しは何も送らない)。離しは押下をどう読んだかの記録に従う(見直しで直した)。L0 は `input::own_keymap`、L2 は `app/ime/virtual_keyboard/own_keymap_tests.rs`。判定 (a)(b)(c) は緑のまま。知った限り(ADR-017 の追記): VK の修飾は効かない、注入は保留の列を通らない、1 キーで keymap を 2 回送る。実機は S7 の s7-wtype。判断は J-339–J-342、J-350 |
| R2b | ネストのホストの頑丈さ(B10-10、B10-13。ユーザーの決定、2026-10-08): 普通のバッファの create_immed の `failed` を拾ってホストを失ったものとする(params を生かす。ADR-013 決定 5 の create_immed は残す)。ホストの wl_seat が消えたら leave を合成して seat を release する(ADR-013 の M2 決定 1 の延長。inhibitor の扱いと seat の付け直しは変えない。B10-UD2)。Z2 より先なら、作り直しの再登録も failed を拾う | —(仕分けの見積りで暦 0.75–1 日。9 章) | 偽のホストの `FailImmed` と `RemoveSeat` で `failed_create_immed_is_host_loss`、`removing_the_host_seat_leaves_the_window_and_releases_it`。**済み(2026-10-10、M3 の波 2)**: 登録の params をバッファと一緒に生かし(`RegisteredBuffer`)、`failed` は `HostError::ImportFailed` から `Stop::HostLost`(終了コード 5)、作り直しの登録し直しも同じ道。ホストの seat の global が消えたら `follow_capabilities(空)` と release、消した seat の事象は捨てる。B10-UD2 は変えない。赤を見た試験 2 つ。ADR-013 の追記 |
| R4b | `xdg_popup.grab` の serial を確かめる(B6-04。ユーザーの決定、2026-10-08): クライアントごとの最新の押下の serial の台帳で、m2-plan 15.4 の N3(`start_drag` の serial)も一緒に固める。速いクリックと Qt / KIO の drop のメニューを壊さない。R4 の隣 | —(仕分けの見積りで暦 0.5–0.75 日。9 章) | B6-04 の赤の試験 2 つと、緑のままの 3 つ。**済み(2026-10-10、M3 の波 2)**: `app::client::user_serials::UserSerials`(クライアントごとの最新のボタンの押下、キーの押下、キーの離し。時間の限りも implicit grab との結びもない)、`grab_popup` は最初にそれを確かめて popup_done、`dnd_requested` も同じ確かめ(N3 の守りを重ねる)。赤 2 つと緑のまま 3 つ、N3 も緑。ADR-017 の追記。**`dnd_requested` の確かめは CP-M3-1a の直しで外した**(2026-10-10。D2-3: 2 つ目のボタンが台帳を進め、最初の押下の正しい drag を取り消した。ADR-017 の追記 CP-M3-1a) |
| Z5b | `ClockActions` の目標の提示時刻、suspend の clamp(ADR-006) | 0.25 | L0: VblankClock、HostFrameClock、FallbackTimer の目標、clamp。**済み(2026-10-10、M3 の波 3 の前半)**: koke-timing の `ClockActions::render: Option<MonoTime>`(目標の提示時刻)、`ClockEvent::Shown { at, refresh }`、crate の中の `target::Targets`(VblankClock と HostFrameClock)、`SimClock`、`SimAdvance`、`MAX_SIM_ADVANCE`(250 ms)。TTY の `on_vblank` はフリップの時刻で `Shown` を `FrameDone` の前に渡し、両方を apply。ネストは `NestedOutputDriver::on_host_presented`。headless(波 2 の R2)は統合で、合成の vblank の時刻で `Shown` を渡した(L3 `the_frame_after_a_vblank_targets_the_next_vblank_of_the_grid`。J-383)。ADR-006 決定 10 の L0 と、L3 `app::tty::gpu_tests::the_frame_after_a_vblank_targets_the_next_vblank`。ADR-006、ADR-013、ADR-019 の追記。判断は J-346–J-349、J-383、J-384 |
| Z7b | 版の範囲の handshake(Rust と C#。C# の Welcome の完全一致の検査を改める。3 の 20) | 0.25 | proptest: 範囲の選び方。v1 のホストが通る。C# の xunit。**済み(2026-10-10、M3 の波 3 の前半)**: `.proto` の `Hello.min_version = 3`(prost と C# を作り直した)、koke-policy の `session::Versions` と `PROTOCOL_VERSIONS`([1, 1]。`PROTOCOL_VERSION` は最大の意味)、`Arbiter::hello` は重なりの最大を返し `version()` で持つ、`SessionError::Version` と `NoVersions`。C# の `PolicySession` は範囲を `Hello` に載せ、`Welcome` の版を範囲で確かめる。proptest、v1 のホスト(min_version 0)の試験、xunit。ADR-022 の追記。凍った記述子の検査は M4 の段 2 の前(J-333)。判断は J-331–J-333 |
| S | S7、解析、ADR と文書、手元の `getDisplayMedia` のページ(`target/` の下、file://。幅と高さ、受けたフレームの数、大きさが変わった回数を画面に出す) | 0.75–1 | — |

**依存**: C0 → C2。T1 → C1(toplevel のソース)、P4。C1 → C2 → C3、C4、P1、P5。C1、T1 → R4。S7a(と要れば Z15)→ C2。Z8 → P2 → P3、P4、P5、P6a、P6b、R3。P3 + P5 → P7。Z7 → Z7b。Z9 → H2。H1 → H2 → H3 → H4 → H5。Z10 → K2 → H5(既定の写し)。R2 は独立(P5 の e2e を軽くする)。

**チェックポイント**(2026-10-10: H1–H3 は M3-0 で済んだので、CP-M3-1a と 1b ではレビューだけ。C6-05): CP-M3-1a(波 2 の C0、T1、C1、R2、H1、H2、K2。観点: カーソルの画素と encode のパス / `ClientCaps` / Host の組み替えと SDK の公開 API)。2026-10-10: 波 2 は R2b、R4b と P1 の見本も入れたので一緒に見る。Smithay の patch 9 の承認もここで聞く)。CP-M3-1b(波 3 の C2、C3、P1–P4、H3、H4、R1、R4、Z5b、Z7b。2026-10-10: 波 3 の前半で早めた R5 もここで見る。観点: キャプチャの同期と資源 / D-Bus の境と呼び手 / ホットリロードの安全 / 契約の handshake(v1 のホストが通る))。CP-M3-2(波 4 の P5–P7、C4、H5、R3、R5。観点: portal と PipeWire と unsafe / ホットリロードの通し / 依存とライセンス)→ 全部の段の e2e → **S7** → 直しの波 5。(2026-10-10、波 3 の後半の統合)C3 と P1 の e2e は波 4 に回したので CP-M3-2 で見る。CP-M3-1b は波 3 の C2、P1 の見本、P2–P4、H4、R1、R4、Z5b、Z7b と、早めた R3、R5、H5 を見る。

**M2 の Codex の見直しから**(M3 の項目の条件に足すもの):

- **H1**: C# の既定のホストは、`KOKE_POLICY_FD` を読んで消し、FD_CLOEXEC を付けてからポリシーを作る(B9-03。xunit)。`GenerationalPolicy` の空の答えを要求の種類ごとに作るか、B9-02 の直し(種類の違う答えは代わりの答えにする。M2 の波 2)に頼るかを決める。付随の命令の今の意味(ADR-018 の Codex の見直しの追記の 3)が SDK の doc(`IPolicy.cs` の `Decide` と `TakeCommands`)にあることを確かめる(M2 のマージの前に書いた。2026-10-08 の R3 の直しで、手で FloatingPolicy に渡している間の例外も書いた。`docs/design/m2-codex-review.md` の 11.4)。SDK の変更(B6-UD3。たとえば activation の workspace の切り替えを、kokeWM が activation を当てた後の事象で行う)は Z7 の形に従う。(2026-10-09、波 1b: B9-03 は入れた(xunit)。空の答えは種類ごとに作らず B9-02 に頼る(ADR-023 の検討した代替案)。付随の命令は `Decision` の `Along` になり、段 1 では今のとおり答えの直前の別の `Commands` で送る(ADR-022 の追記 M3 の H1 の 3))
- **H4**: B5-03 と B5-04(ユーザーの決定、2026-10-08。B5-UD1、UD2)。終了で監督するサービスに SIGTERM、grace、SIGKILL、刈り取り(B5-03)と、失敗して起こし直す起動と Terminate を送った起動のプロセスグループを終わらせてから次を起こすこと(B5-04。clean exit と restart=never では触れない)を作る。仕分けの赤の試験(B5-03 の 2 つ、B5-04 の 2 つと守り 1 つ)を条件にし、ADR-020 決定 1 を置き換える新しい ADR を書く(範囲は ADR-020 の Codex の見直しの追記の 12 で決めた。追記でなく新しい ADR にするのは 2026-10-09 のユーザーの決定。ADR-020 の追記)。`arm_kill` を group の条件に替えるなら、B5-08 の「刈ったらタイマを外す」を「group が空になったら外す」に替える。ホストが起こす notify-send は、setsid しなければ group の member になる。(2026-10-10)波 3 の前半の H4 には入れていない(J-323、J-336)。H4 の残りとして、赤の試験から入れる。(2026-10-10)波 3 の後半で入れた(H4 の行、ADR-026。赤の試験 B5-03 の 2 つ、B5-04 の 2 つと守り 1 つ。notify-send は setsid で起こす)。
- **H5**: 設定のディレクトリの置き換えと、ディレクトリの symlink の付け替え(B5-09 と同じ穴)を試験の条件に。(2026-10-10)波 3 の後半で入れた(xunit の `PolicySourceTests`)。
- **C0**: lock の間は、lock のクライアントでない cursor surface をタイルに描かない(B8-01 の試験を緑のまま)。タイルを読む encode の変種も、有限で大きすぎる reference white を断る(B8-03)。
- **C2**: キャプチャの encode も B8-03 の断りを通る。クライアントの dmabuf のテクスチャ(`vk_smithay` の cache)は、書き手を呼び手が待つ import(koke-gpu の `import_awaited_dmabuf`)で、フレームは書き手の fence を GPU で待たない(B1-01 の改め。pre-commit の待ちに任せる)。キャプチャが blocker を通った commit の外でクライアントのバッファを sample するなら、その cache を使わず、印のない import(`import_dmabuf`。B1-01 の待ちが守る)にする。キャプチャの描画先(クライアントのバッファ)と `copy_to_host` の元は、印に関わらずいつも待つ。
- **R2b、R4b**: 上の表(ユーザーの決定、2026-10-08)。

### 流れ(波)

| 波 | 中身 |
|---|---|
| 0(M2 を閉じる間。CPU だけ、`target/m3-0/` に草案) | Z5 の ADR-006、Z6、Z7 の設計、Z11 の追記の草案(Z9 は済み) |
| 1(main へのマージの後、ブランチ `m3`。Codex が詰まれば決めること 11) | Z13(整理。コミットなし。Z1 のビルドの前に空きを作る)→ Z11(オフラインの解決の試しと `check-deps.sh` の検査)→ Z1(最初のコミット)→ Z2(Z12 と並べ、Z2 の L2 は Z12 の後)、Z3、Z4、Z10、Z8(gate)、Z14 → CP-M3-0 → S7a。H1–H3(C# だけ)は並べてよい |
| 1b(S7a の後) | S7a の直し(0.25–0.5 週。予備から)と、要れば Z15 |
| 2(CP-M3-0 の直後から。S7a を待たない) | C0、T1、C1、R2、K2、P1 の設定の見本 → CP-M3-1a(H1、H2 は M3-0 の波 1b で済み。CP-M3-1a ではレビューだけ)。**済み(2026-10-10)**。R2b と R4b も入れた |
| 3(C2 以降は S7a と Z15 の後) | C2、C3、P1 の e2e、P2、P3、P4、H4、R1、R4、Z5b、Z7b → CP-M3-1b(H3 は M3-0 の波 1b で済み。CP-M3-1b ではレビューだけ)。**前半は済み(2026-10-10)**: P2、P3、H4(B5-03 と B5-04 を除く)、Z7b、R1、Z5b と、波 4 から早めた R5。**後半も済み(2026-10-10)**: C2、P4、R4、H4 の残り(B5-03、B5-04、ADR-026)と、波 4 から早めた R3、H5。C3 と P1 の e2e は波 4 に回した(J-486)。**波 3 は済み** |
| 4 | (2026-10-10 に改めた。J-486)C3、C4、P5、P6a、P6b、P7、P1 の e2e、カーソルのセッション(C2 の残り)→ CP-M3-2 → 全部の e2e → S7。H5、R3(波 3 の後半)と R5(波 3 の前半)は済み。**済み(2026-10-10)**: C3、C4、P5、P6a、P6b、P7、P1 の e2e、カーソルのセッションと、P4 の残り(`PORTAL_DIALOG` の積み方)、R3 と R4 の e2e。P7 の e2e の 2 つは統合で書いた(J-551)。**CP-M3-2 も済み(2026-10-10)**: CP-M3-1b と CP-M3-2 の直しの束(E1–E3、F1–F3)を合わせた。残りは全部の e2e → S7 |
| 5(S7 の後) | S7 の直し(0.25–0.5 週。予備から)と、任意の S7b(30 分。落ちた実行だけ) |
| 6 | 受け入れ、ADR、残りの Codex、main へのマージ(承認) |

- (2026-10-09)波 1b で Z12、Z2 の最初の波、Z10、Z16–Z19 と H1–H3 を入れた。次の波は Z2 の作り直し(と Z3、Z4、Z8、Z14)→ CP-M3-0 → S7a。
- (2026-10-09)Z2 の作り直しの波を入れた。s7-hang の道具と実行は、その後ユーザーの判断で入れた(7.2)。次は Z3、Z4、Z8、Z14 → CP-M3-0(この波の Codex の見直しを含む)→ S7a。
- (2026-10-09)波 2 で Z3、Z4、Z8、Z14 と小さな後続 2 つを入れた。次は CP-M3-0(Z2 の作り直しの波と波 2 の Codex の見直しを含む)→ S7a の準備(tty-run.sh の s7a-baseline)→ S7a。
- (2026-10-09)S7a の準備を入れた(7.1 の「S7a の準備」)。S7a は `scripts/tty-run.sh s7a` の 1 回の呼び出し。
- (2026-10-10)CP-M3-0 を閉じた(Codex の見直しの記録 `docs/design/m3-codex-review.md`、12.1 のユーザーの決定)。`main` を 6ab8dbd に進めた。次は S7a と波 2(S7a を待たない)。S7 の前に、C1-04 の (a) の道具の直しと R2-01–R2-03 を 1 つの小さな波で。
- (2026-10-10)閉じの波で C1-04 の (a)、R2-01–R2-03、C1-05、C4-01、C4-09、C4-10 を直し、Z14 の headless の基準線を取り直した(冒頭の追記)。このコミットは次の `main` へのマージの前に Codex に見せる。次は S7a と波 2。
- (2026-10-10)波 2 で C0、T1、C1、R2、K2、P1 の設定の見本と、R2b、R4b を入れた(各行の「済み」)。統合で、script の試験 `the_hang_driver_runs_the_tool_once_with_its_confirmations` の時々の落ち(`hang-tool.pid` の開始の時刻が空)を直した(7.2)。次は CP-M3-1a(Codex の見直し。Smithay の patch 9 の承認)→ 波 3。
- (2026-10-10)波 3 の前半で P2、P3、H4(B5-03 と B5-04 と新しい ADR を除く)、Z7b、R1、Z5b、R5 を入れ(各行の「済み」)、CP-M3-1a の Codex の見直し(記録 `docs/design/cp-m3-1a-review.md`)の直しの波(D1、D2、D3D4)を合わせた。統合で、Z5b の `Shown` を波 2 の headless にも渡した(Z5b の行)。次は R(この直しと波 3 の前半を Codex に見せる。記録の 7 章)、ユーザーの承認(Smithay の patch 9–11、`VIRTUAL_KEYBOARD` を `ORDINARY` に)、波 3 の後半(C2、C3、P1 の e2e、P4、R4、H4 の B5-03 と B5-04)→ CP-M3-1b。`main` は 6ab8dbd のままで、次のマージの前に M3 の Codex の見直しが要る。
- (2026-10-10)波 3 の後半で C2、P4、R3、R4、H4 の残り(B5-03、B5-04、ADR-026)、H5 を入れた(各行の「済み」)。3 つの作業(P4 と R3 と R4、H4 の残りと H5、C2。どれも 21722e5 から作り、軽い見直しの後)を、その順に合わせた。判断は `docs/design/judgment-log.md` の 15 章(J-416 から)。波 3 はこれで済み。C3 と P1 の e2e とカーソルのセッションは波 4 に回した。次は CP-M3-1b(この波と波 3 の前半を Codex に見せる。H4 と H5 で決めた CP-M3-1b の 3 つの項、R4 の sandbox に見える global、R3 の `DBUS_SYSTEM_BUS_ADDRESS` を聞く)→ 波 4。`main` は 6ab8dbd のまま。
- (2026-10-10)波 4 で C3、カーソルのセッション、C4、P5、P1 の e2e、P6a、P6b、P7 と、P4 の残り(`PORTAL_DIALOG` の積み方)、R3(`nested_logind_sleep`)と R4(`nested_security_context`)の e2e を入れた(各行の「済み」)。3 つの作業(Cap、PW、Portal。どれも 7d05bff から作り、軽い見直しの後)を、その順に合わせた。Portal の作業は /home の空きが 40 GB を割って止まったので、その門と P7 の e2e の 2 つは統合で回し、書いた。判断は `docs/design/judgment-log.md` の 17 章(J-492 から)。**波 4 は済み**。次は CP-M3-1b の直し → CP-M3-2(波 4 を Codex に見せる)→ 全部の段の e2e → S7。`main` は 6ab8dbd のまま。
- (2026-10-10)CP-M3-1b と CP-M3-2 の直しの 6 つの束(E2、E3、E1、F1、F2、F3)を合わせた(記録 `docs/design/cp-m3-1b-review.md`、`docs/design/cp-m3-2-review.md`。判断は `docs/design/judgment-log.md` の 18 章)。**CP-M3-1b と CP-M3-2 は閉じた**。次は全部の段の e2e → S7a と S7(ユーザー)→ Z15(S7a しだい)→ M3 の受け入れ。`main` は 6ab8dbd のまま。
- kokewm-core を同時に触る作業者は 2–3 まで。H1–H3 は C# だけで Rust とぶつからない。H4 と H5 は kokewm-core(Supervisor、設定)に触るので 2–3 人の数に入れる。
- S7a を待つのは C2 以降(と P1 の e2e)だけ。S7a の結果が止めるのはキャプチャのエンジンだけで、C0、T1、C1、R2、K2、H は基準線に依らない。
- P5 が遅れたら S7 は xdpw の経路(P1)で 2.2 の 1–2 と 4 を確かめ、xdp-gnome の分を後のセッションに分ける。

## 6. テスト

### 6.1 層

- L0(`check.sh`): `RecoveryGuard`(60 秒に 3 回、10 秒でフリップなし)、koke-timing の目標の時刻と clamp(Z5b)、`capture` の期限と履歴と輪、`wm::export` の差分、`koke-dbus` の期限と ID と面の外し方、版の範囲、`defaults` の判定、`Dirs` の 3 行、終了コードから `ExitKind` への写像、取りこぼしの分け方(3 の 52)、本物のアドレスを断る Fixture。
- L1 / L2(`check.sh`): Fixture(2 出力)と偽物の一式。偽のレンダラの `DeviceLost`、`FakeKms`、偽の `FrameSink`(core の testkit)、偽の `MutterBackend`(P2)。キャプチャの開始と停止の 1000 回、ロストの 100 回(4.2 の組み合わせを含む)、キャプチャ中のロストの 100 回で台帳。隠れた窓のキャプチャ中の callback。旗のない `debug gpu-lost` を断る。D-Bus の呼び手の検査。
- L3(`check-gpu.sh`): カーソルのゴールデン(C0)、キャプチャのゴールデン(出力、窓、clip、カーソルの 3 つのモード)、本物の VkDevice の作り直し 100 回(commit しない layer の surface つき。`gpu.devices` 1)、キャプチャ中のロスト 10 回、パスの時刻、shm の中身、読み戻しの中身。
- e2e(`check-gpu.sh`): 煙と全部の 2 段。(2026-10-09、Z12: 段は `scripts/e2e-tiers.sh` の一覧で、`check-gpu.sh --tier smoke|full` が回す。今の煙は既存の e2e から選んだ 10 本(sway の Fixture と Z12 の試験の枠、入力、終了、layer、Vulkan のホストのパターン、IME、C# のポリシー、satellite)、全部の段が足す重い試験はクライアントの開閉 200 回の 2 本。下の名前の試験は、できたときに一覧に足す。一覧の名前が実在することは `gate_scripts` が見る)
  - 煙(CP ごと): `nested_capture_output`、`nested_capture_toplevel`、`nested_device_lost`、`nested_policy_hot_reload`、`nested_xdpw_screencast`。
  - 全部(セッションの前): 上に加え、`nested_mutter_screencast_4k60`(D-Bus を直接呼ぶ。10 分)、`nested_xdp_gnome_contract`(X5 の記録と同じ呼び出し)、`nested_portal_restore_token`、`nested_screenshot_portal`、`nested_security_context`、`nested_logind_sleep`、`nested_title_marker`(3 の 51)、`headless_capture`、`nested_ime_skk`(上げの後)。
  - (2026-10-10、波 4 の統合)今の名前(`scripts/e2e-tiers.sh`): 煙は `headless_capture`、`headless_capture_toplevel`(`nested_capture_toplevel` の代わり。J-500)、`headless_mutter_screencast`(P5)、`headless_mutter_window_screencast`(P5 の窓。CP-M3-2 の F2-6)、`nested_device_lost` ほか。`nested_xdpw_screencast` は sway と portal の一式が要るので煙でなく全部の段(ignored)に置いた。全部の段が足すのは `headless_mutter_screencast_4k60`(`nested_mutter_screencast_4k60` の代わり。10 分)、`nested_xdpw_screencast`、`nested_xdp_gnome_contract`、`nested_portal_restore_token`、`nested_xdp_gnome_window_cast`(CP-M3-2 の F2-6)、偽の Mutter の `fixture_xdp_gnome_contract` と重い 3 本。`nested_screenshot_portal`、`nested_shell_screenshot_golden`、`nested_security_context`、`nested_logind_sleep` は既定で回る(全部の段に入るが煙ではない)。`nested_title_marker` は印の値(C4 の任意)がないのでまだない。
- C#(`check-cs.sh`): 世代、ID、例外、印と pending の状態の表、見張り、キャッシュ、last-good の MVID、Unload、終了コード 75。故意に壊した見本のポリシー(投げる、止まる、`Exit(0)`、深い再帰)を `policy/Koke.Policy.Tests/Samples/` に置く。

### 6.2 偽物と専用の環境

- **偽のロスト**: L2 は偽のレンダラが指定の submit で `DeviceLost` を返す。L3 は `GpuDevice::mark_lost`(製品のビルドにある)。e2e は `kokectl debug gpu-lost`(`--debug-allow-gpu-lost` のついた kokeWM だけ。守りの窓を短くする設定も同じ旗)。
- **専用のバス**: Sandbox の中の `dbus-daemon` は、試験のサービスのディレクトリ(xdg-desktop-portal、xdp-gnome、xdpw、xdg-permission-store、偽の Mutter)だけを持つ(GNOME の helper を起動しない。X5 の 1 回だけ標準のディレクトリ)。permission store の DB は Sandbox の `XDG_DATA_HOME`。system bus は `DBUS_SYSTEM_BUS_ADDRESS` で別の `dbus-daemon` を指し、偽の `org.freedesktop.login1` を置く。アドレスは試験から kokeWM へ明示に渡し、Fixture は本物のアドレスを断る(3 の 47)。(M3 の Codex の見直しの C3: `PrivateBus` の Drop は、bus が activate したサービスとその子を含む process group ごと終わらせる。testkit の `addresses` は Sandbox の中のソケットだけを受ける)
- **専用の PipeWire**: testkit の最小の設定で `pipewire -c <それ>`(3 の 48)。読み手は試験の道具(seq、damage、大きさを数える)。session manager なしで link できるかは Z12 で確かめ、だめなら wireplumber を専用の profile(monitor をすべて切る)で起こす。(2026-10-09、Z12: できる。videotestsrc の node と `pipewiresrc autoconnect=false` の消費者は、`pw-link` で手でつなぐと流れる。wireplumber は要らない。ただし 3 の 48 の一覧に `module-access` が要る(ないとどのクライアントにも権限が付かない)。クライアントの `client.conf` も専用にする(既定のものは module-rt で system bus の RTKit に聞く)。e2e の `private_services`)起動の後に `/proc/<pid>/fd` を読み、装置を開いていたら試験を落とす。(2026-10-09、X5: 最小の PipeWire 1.6.9 で videotestsrc の adapter の node を `pw-cli destroy` すると、daemon が `spa/plugins/support/loop.c` の assert で落ちる。X5 の偽の Mutter は node を消さずに残した。P2 と P5 の試験はこれを踏まない形にする)
- **xdp-gnome**: 専用のバスで `xdg-desktop-portal` と xdp-gnome を、`XDG_CURRENT_DESKTOP=kokeWM` と試験の portals.conf で起動する。ピッカーは `testkit::host_input` のキーで選ぶ(手順は X5 で決める)。
- **本物の mutter(X5 だけ)**: Sandbox の中で `mutter --headless --wayland --no-x11 --virtual-monitor 1920x1080` を起こし、introspection と xdp-gnome の呼び出しの記録を取る(3 の 14)。kokeWM のセッションの外で、fingerprint を前後に。
- **ネスト**: 今までどおり、専用の headless sway の中の kokeWM。R2 の後は headless のバックエンドでも回す。
- **置き場**: e2e は `target/stage/usr/{share,lib}/kokewm`(K2)を `--data-dir`、`--lib-dir` で渡し、本物の道(skel の写し、`source = "policy"`、Launcher の既定の argv)で回す。

### 6.3 不変条件と許容差

- キャプチャ: seq の抜け 0、読み手が読み終える前にバッファを書かない、止めた後のプールのバイト 0。隠れた窓のキャプチャ中、クライアントの commit は interval に従う(60 fps で 55 回/秒以上)。
- ロスト: クライアントの切断 0、作り直しの後の台帳が前と同じ、`gpu.devices` 1、modeset 0、ゴールデンが前と同じ。
- カーソル: SDR と HDR で M2 と ±1 コード。
- 期限: ManualClock で正確に。e2e は数とログの印で待ち、時間で待たない。

### 6.4 安全

- xdp-gnome、xdpw、PipeWire、dbus-daemon、mutter は Sandbox の中だけ。ユーザーの portal とバスと PipeWire に触らない。koke-dbus と koke-pipewire はアドレスを明示に受け、既定に落ちない(3 の 47)。
- `desktop-fingerprint.sh` に足す事実(R1): ユーザーのバスで `org.gnome.Mutter.ScreenCast`、`org.gnome.Mutter.DisplayConfig`、`org.gnome.Shell.Introspect`、`org.gnome.Shell.Screenshot`、`org.freedesktop.impl.portal.desktop.gnome`、`org.freedesktop.impl.portal.desktop.wlr` の持ち主(NameHasOwner。サービスは起こさない)、`/run/user/<uid>` で listen している `pipewire-*` のソケット、pipewire、wireplumber、xdg-desktop-portal* のプロセス。
- 本物の GPU の hang は自動の試験に入れない。s7-hang の道具は名前で門が止める。
- ホットリロードの試験は Sandbox の `XDG_CONFIG_HOME`、`XDG_STATE_HOME`、`XDG_CACHE_HOME` と、kokeWM が渡す場所の環境変数(3 の 32)を使い、`--state-dir` と `--cache-dir` を明示する。
- GPU の試験の門は 3 の 42。

## 7. ユーザーのセッション

### 7.0 共通

- 日常は Wayfire(決定 1)。kokeWM はこのセッションだけ。手順書はスマートフォンで読める形で送る。セッションの前に関門(候補のビルドを `target/tty-subject` に凍結、C# のホストも publish し K2 の `target/stage` の木に組む、`--dry-run` と `kokewm --check-config`)。S7 は `target/stage` の木で起動し、`[policy] host` を使わない(本物の道を回す。A11)。
- **S7 の形**(決めること 8。R3):
  - (a)【推奨】tty-run.sh を広げる。実行の専用のバスに選んだサービスのディレクトリ(xdg-desktop-portal、xdp-gnome、xdp-kde、xdpw、xdg-permission-store)を置き、セッションごとの `XDG_DATA_HOME` を使う(restore token はセッションの中の再起動を越えて残り、ユーザーの `~/.local/share/flatpak/db` には書かない)。PipeWire は 3 の 48 の最小の専用のもの。Wayfire は VT2 に残してよく(s7-hang を除く)、import はしない。抜け方は M2 と同じ(Mod+Shift+E を 2 回、Ctrl+Alt+F2。固まったら SysRq+R → Ctrl+Alt+F4 で、kokeWM に打たずにすぐ Ctrl+C。m2-plan 7.0)。本物のバスでの import、portal の起動し直し、kokeWM の再起動を xdp-gnome が越えるかは、M4 の乗り換えを決めるセッションで見る。
  - (b) U4 と同じく本物のバスで、Wayfire からログアウトする。前に `systemctl --user stop 'xdg-desktop-portal*'`。後は、きれいに終わったときも、Wayfire にログインする前に必ず同じコマンドを打つ(要約に WARNING が出たときも)。走っている xdg-desktop-portal は `XDG_CURRENT_DESKTOP=kokeWM` を持ち続け、Wayfire は環境を import し直さないので、次の Wayfire の画面共有が kokewm-portals.conf に振られるため。抜け方は m2-plan 7.0 でなく `target/m2-u4/u4-procedure.md` の 5 章(VT2 には何もない)。`~/.local/share/flatpak/db/screencast` に項目が増えることを事前に伝える。
  - どちらの形でも、設定はセッションの `--config-dir`、`--state-dir`、`--cache-dir`(ユーザーの `~/.config/kokewm` は読まない、書かない)。kokeWM の起動し直しは人の手順でなく、実行を分けて行う。
- (2026-10-10、P2)kokeWM の TTY のセッションは既定で `org.gnome.Mutter.DisplayConfig` をセッションバスに DO_NOT_QUEUE で取り、監督するサービスは名前を取り終えるまで(2 秒まで)待つ。tty-run.sh の実行はどれも専用のバスなので触れない。ログインの本物のバスで走る形(u4-session.sh、S7 の (b))では、同じユーザーの走っている Wayfire のセッションの xdp-gnome がその名前を見うる。要らなければ `[portal] mutter = false`。
- 1 つしか起動できないアプリは使い捨てのプロファイルで(OBS も。7.2)。
- エージェントは S7a と S7 の間、何も回さない(5 章の表)。
- 証拠は 7.3 の規則で残す。
- S7a は portal を使わないので、S5 と同じく Wayfire を VT2 に残してよい。
- デスクトップとの往復のある実行は、`tty-run.sh` の割り当ての門(Z12 の B)が、同じ呼び出しの前の kokewm の実行のログを読む。往復のある実行で始まる呼び出し(s6a など)は、前に s5a-check のような確かめの実行を同じ呼び出しに入れる(なければ門が FAIL で止める)。

### 7.1 S7a(TTY、20–30 分。CP-M3-0 の後。決めること 2)

| 実行 | 内容 | 見ること |
|---|---|---|
| s7a-baseline | 3 出力(DP-2 は 144 Hz の 1.5)、session のビルド、foot、使い捨てのプロファイルの firefox で手元の `page.html`、mpv `av://lavfi:testsrc2=size=1920x1080:rate=60`(s6-media と同じ)。10 分。終わりの 1 分は DP-2 の全画面の foot に大量の出力(`seq` など)を流す(S15) | パスごとの時刻、取りこぼしの分け方(3 の 52。合成器のせいが 0 か)、shm の上げの p99 が 2.5–3 ms 以下(2.1 の 4) |
| s7a-lost | `--debug-allow-gpu-lost` のついたこの実行だけの設定で、tty-run.sh が 40 秒ごとに自動で 5 回注入する(foot、firefox、mpv、gtk4-demo が開いた状態。60 秒に 3 回の守りに当てない)。ユーザーは見るだけ | クライアントが生きている、出力ごとの黒い時間(kokewm.log の「gpu lost」から各 head の最初のフリップまで。要約が出す)、台帳、`gpu.devices` 1 |
| s7a-ime | s6-ime と同じく、`~/.config/fcitx5` と `~/.local/share/fcitx5` の写しを専用の `XDG_CONFIG_HOME` / `XDG_DATA_HOME` に置き(tty-run.sh の写しの道)、fcitx5-skk で foot に打つ(Smithay の上げの後) | 確定、候補の窓 |
| 任意(別の実行、+15 分) | U4 が覆わなかった M2 の再確認(アンプの後の HDMI の絵、s6-media の再実行) | m2-plan 15.10 の項目 |

- s7a-lost の形(2026-10-09、Z2 の作り直しの波で実装): 3 出力の 144hz、この実行の `bin/kokectl`、終わりは exit のバインド、上限 900 秒。背景の `lost_driver` が kokewm.log の `IPC listening path=` の socket に `kokectl debug gpu-lost` を送る。最初は listen の 30 秒後、次からは前の作り直しの行 `gpu recovered n=<n>` の 40 秒後。60 秒待っても作り直しの行がないか、`gpu lost too often` が出たら、それ以上注入しない。手順は `lost.log` に書き、foot の窓がそれを出す。`start.txt` に時計の行 `clock: realtime_ns=… monotonic_ns=…`(CLOCK_REALTIME と CLOCK_MONOTONIC を続けて読んだもの)を書き、tty_report はそれで kokewm.log の時刻(realtime)を stats.log の時刻(monotonic)に置く。(2026-10-10、Codex の見直しの C4-08)実行の終わりにも同じ時計の行を `end.txt` に書き、2 つの行の realtime と monotonic の差が 20 ms を超えて食い違えば(実行の途中で CLOCK_REALTIME が step した)、どちらかの行がなければ、黒い時間は not known にする(s7a-lost は FAIL)。tty_report は 5 回の注入がどれも作り直されたこと(`GPU device losses: 5 logged, 5 rebuilt`)を条件にし、各 head の黒い時間(`gpu lost` から、`gpu recovered` の後に描いたフレームの最初のフリップまで。ロストの前に積んだフレームのフリップは数えない)を注に出す(目安 1 秒未満)。フリップは次のロストの `gpu lost` より前のものだけを数える(次のロストの後のフリップは前のロストの復帰の証ではない。2026-10-10、Codex の R の R-03)。(2026-10-10、Codex の見直しの C4-07)数だけでなく、どのロストもきれいに作り直されたことも条件にする(`each injected loss rebuilt cleanly (…)`): `gpu recovered` の `n` が実行の中の順番、`outcome=idle`、`devices=1`(`gpu.devices` 1)、どの head もその後にフリップし、黒い時間が負でない。時計の行は s7a-lost と同じコミットで入ったので、時計の行のない s7a-lost は FAIL にする(黒い時間が「not known」の通る実行はない)。判定は S7 の受け入れと同じ `Loss::problems` で、違うのは期待の `outcome` だけ。`lost_driver` は自分で終わると終了コードを `lost-driver-exit` に書き、tty-run.sh と tty_report はそれが 0 であること(5 回を注入し、どれの作り直しも見た)も条件にする(終わりの前に実行が止めた driver は書かない。2026-10-10、Codex の見直しの C4-06)。`kokewm_core::app::recovery` の WARN `gpu lost` はこの実行でだけ許す(tty_report の allowlist と tty-run.sh の要約が同じに分ける)。頼る行: `gpu lost`(WARN、`kokewm_core::app::recovery`)、`gpu recovered n=… epoch=… timeline_from=… outcome=idle|lost-retired devices=…`(INFO。`outcome` に引用符はつかない)、`gpu lost too often`(WARN か ERROR)、`IPC listening path=`。これらの行の唯一の写しは `crates/kokewm-core/tests/fixtures/recovery-log.txt` で、kokewm-core の試験が本番の書式で書いた行と比べ、e2e の試験が tty_report と tty-run.sh の型に通す(2026-10-09、波 2 の小さな後続。ADR-021 の追記)。

- s7a-baseline の読み方(2026-10-09、Z14): tty_report はフレームを見るどの実行の報告にも、基準線の note を 2 つ出す(`tty_report::baseline`)。1 つ目は「missed vblanks on all heads (m3-plan Z14, 3 の 52): kokeWM's N (CPU c, GPU g), late-commit l, of D due flips; …」と、head ごとと all の表(期待のフリップ、取りこぼし、late-commit、kokeWM CPU、kokeWM GPU、unclassified、no GPU window)。S7a で見るのは all の行の kokeWM CPU と GPU の和で、0 なら 2.1 の 9 の基準線を満たし、0 でなければ Z15(2.4)。どのフレームかは head ごとの note「missed vblanks by cause」が seq で名指す。late-commit は数えて記録するだけ。unclassified(前のフリップか時刻のない取りこぼし)と no GPU window(窓に GPU の時刻がなく、窓を 0 とした取りこぼし)が 0 でなければ、その分は分け方が当てにならないので stats.log の行を読む。2 つ目はフレームの時刻の表(head ごとに、時刻のある submitted の数、kokeWM の CPU の描き始めから commit まで(shm の写しを含む)、GPU のパス(upload、scene、backdrop、encode)と合計の p50/p99、合計の最大。ms)で、パスごとの時刻はこれを記録する。2.1 の 4 の shm の p99 は、終わりの 1 分(DP-2 の全画面の foot に `seq`)の DP-2 の render-commit の p99 で読む: 全体の表は他の時間と混ざるので、stats.log の `output=DP-2` の行のうち終わりの 1 分(`t_render` で切る)を別のファイルに写し、`KOKEWM_STATS=<そのファイル> cargo test --offline -p kokewm --features e2e --test e2e -- --ignored --exact tty_report::tests::stats_baseline --nocapture` で同じ表を作る(横に `baseline.txt`)。tty-run.sh の s7a-baseline の実行と tty_report の期待は Z14 では入れていない(S7a の準備で、s7a-lost と同じ形で足す)。(2026-10-09、S7a の準備: s7a-baseline の報告はこの表を自分で出すので、手で切るのは確かめ直すときだけ。下の「S7a の準備」)
- headless の基準線(2026-10-09、Z14。実機の数は S7a): kokewm-core の `#[ignore]` の `app::tty::gpu_tests::baseline::headless_baseline` を session のプロファイルでビルドし(`scripts/check-gpu.sh -p kokewm-core --cargo-profile session --run-ignored only …`)、50 秒ずつ 3 回。DP-2 だけ(3840x2160、144 Hz、スケール 1.5)の `FakeScanout` に、表示を写した vblank(testkit の `PacedDisplay`。queue され GPU が終えたフレームだけをその vblank でフリップし、ほかの vblank は番号だけ進む)でフリップを届け、1920x1080 の shm を frame callback ごとに全面で commit し直す端末と、1280x720 の shm を 16.7 ms ごとに commit し直す 60 fps の動画を載せた(validation なし)。結果: 期待のフリップ 7199、7199、7200 のうち kokeWM の取りこぼしは 1(CPU)、1(GPU)、0。late-commit は 0。render-commit の p50/p99 は 1.88/2.85、1.95/2.86、1.88/2.84 ms、GPU の合計は 1.60/1.68 ms(最大 2.2 ms。encode 1.11、scene 0.42、upload 0.07 ms)。試験のループのフリップの届きの遅れは 2 回目と 3 回目で p99 67 µs と 56 µs、最大 0.31 ms(1 回目は測っていない。2 ms を超えたものはなく、取りこぼしは試験の届けの遅れではない)。1 回目の取りこぼし(seq 4749)は描き始めが前のフリップの 5.7 ms 後(ふだんは約 0.2 ms)、2 回目(seq 4590)は render-commit が 6.45 ms(ふだんは約 1.9 ms)で、commit が期待の vblank の 0.27 ms 前になり GPU の時間がなかった。どちらも始めから 32–33 秒のところで、3 回目にはない。原因は調べていない(Z15 の手がかり。この試験はクライアントを同じスレッドで動かし、機械のほかの負荷も除いていない)。実機と違うところ: scanout がない(フリップは偽物)、vblank はこのループが約 1 ms ごとに見る、head は 1 つ(S7a は 3 つ)、クライアントは描かない shm の commit で foot、firefox、mpv ではない。記録は git の外の `target/m3-0/wave2/gpu-logs/z14-baseline{,2,3}/`(stats.log と baseline.txt)と `z14-base{1,2,3}.log`。【C2-02(2026-10-10)の後は取り直しが要る: `t_damage` が commit の適用の時刻になり、late-commit と kokeWM CPU の分け方が変わりうる。上の数は直しの前の `t_damage`(反復の後処理の終わり)で数えたもの。`#[ignore]` の試験なのでユーザーの許しを得て回す。2026-10-10 に CP-M3-0 でユーザーが許した(12.1 の 9)】
  - 取り直し(2026-10-10、CP-M3-0 の閉じ。C2-02 の後の木(6ab8dbd)、同じコマンドで 50 秒を 3 回。05:32–05:38): 期待のフリップ 7190、7196、7173 のうち kokeWM の取りこぼしは 8(CPU 2、GPU 6)、4(GPU 4)、26(CPU 4、GPU 22)。late-commit は前の 3 回と合わせて 6 回とも 0。unclassified と no GPU window も 0。render-commit の p50/p99 は 2.00/3.06、1.98/3.12、2.02/3.31 ms(前より p50 で約 0.1 ms、p99 で 0.2–0.47 ms 高い)。GPU の合計は 1.61/1.69 ms(最大 2.21 ms。encode 1.11、scene 0.43、upload 0.07 ms、backdrop 0)で、前の 1.60/1.68 ms と変わらない。どのフレームにも GPU の時刻があった。試験のループのフリップの届きの遅れは p99 48.5、45.5、56.6 µs、最大 1.72、0.67、1.11 ms で、2 ms を超えたものはない(取りこぼしは試験の届けの遅れではない)。
  - 読み: GPU の取りこぼしは、commit が期待の vblank の 0.14–3.04 ms 前に着き、GPU の仕事は約 1.6 ms なのに外したもので、GPU が他の仕事で塞がり始まりが遅れたと読む(前の 1 つの GPU の取りこぼしは commit が vblank の 0.27 ms 前の、別の形)。CPU の取りこぼしは、下の seq 4898 のほかは render-commit が 6.4–9.1 ms(ふだんは約 2 ms)。取りこぼしは固まって出た(1 回目は 6 つが 28.5–28.6 秒、3 回目は 26 のうち 22 が始めの 5.2 秒)。測った間、ユーザーのデスクトップが同じ機械と Arc の GPU で動いていた(負荷の平均 10–16、swap は満杯、firefox が CPU の約 70–80 %、ほかに electron、wayfire、vrcx。ほかのエージェントのビルドはビルドの錠で待っていた)。数の増えはこの負荷のせいと読むが、この 3 回では示せない(推測。Z15 の手がかり。S7a は Wayfire をログアウトした TTY で測る)。
  - C2-02 は取りこぼしを原因の間で動かしたか: 動かしていない。新しい 38 の取りこぼしは、新しい `t_damage` で数えても描き始めで数えても同じに分かれる。ただ 1 つ、1 回目の seq 4898 は `t_damage` では kokeWM CPU(damage は期待の vblank の 10.8 ms 前、描き始めはその vblank の 10.5 ms 後。commit の着きと描き始めの間に 21 ms の停止)で、描き始めで数えれば late-commit になる。C2-02 が正しく数えるための形のもの。どの取りこぼしも damage は late-commit の締めの 5.9 ms 以上前で、分けの境に近いものはない。この試験では `t_damage` は約 0.1 ms しか動かない(前のフリップから damage までの p50 は −3.80 から −3.83 ms、前は −3.90 から −3.95 ms。回ごとと負荷の揺れの中)。同じ解析で前の 3 回の分け方を再現した(seq 4749 は CPU、seq 4590 は GPU)。
  - 表は stats のファイルだけを読む `#[ignore]` の `tty_report::tests::stats_baseline` で作った(GPU は使わない)。前後の `desktop-fingerprint.sh` は 3 回とも同じ(29 行でバイトまで同じ、`--compare` は unchanged、残ったプロセスなし)。記録は git の外の `target/m3-0/close/z14/`(実行のログ、stats.log と baseline.txt、指紋、負荷、取りこぼしごとの時刻と分け方 `base{1,2,3}.misses.txt`)。

- S7a の準備(2026-10-09。ブランチ `m3`、5b530af の上):
  - 筋書き: `scripts/tty-run.sh s7a` は `s7a-check` → `s7a-baseline` → `s7a-lost` → `s7a-ime` を順に回す。最初の `s7a-check`(`--tty-check --exit-after 10s`。DP-2 を 144 Hz にした `outputs.toml` で 3 つのモニタの識別と当たる `[[output]]`)は、往復のある実行の割り当ての門(7.0、Z12 の B)が読む kokewm のログを作る。S7a の実行は今は往復をしないが、確かめの実行を先に置く形を s5a と同じにした。任意の分(アンプの後の HDMI の絵、s6-media の再実行)は名で回す(`scripts/tty-run.sh s6-media`)。セッションのディレクトリは `target/tty-sessions/<時刻>-s7a/`、設定は S5 の形(DPMS なし、xwayland なし。IME は s7a-ime だけ)。
  - s7a-baseline: `--exit-after 600s` で自分で終わる(外側の TERM は 630 秒。終了のバインドは要らない)。foot(実行の `bin/kokectl`)、flood の窓(foot)、firefox(使い捨てのプロファイルで手元の `page.html`)、mpv の testsrc2。flood の窓の `flood.sh` は始まる時刻を出し、それまでに DP-2 へ動かして Alt+Mod+F で全画面にするよう求め、530 秒の後(実行の終わりの約 70 秒前)から終わりまで `seq` を流す。実行の文は、M2 の Codex の見直しの 9.3 のうち、1 つのマウスのクリック、ドラッグ、Mod+ドラッグと、kokectl が答えること(foot で `kokectl debug frames`)を求める。9.3 のサービス(fcitx5、ポリシーのホスト、satellite、`[[startup]]`)、fcitx5 の fd、環境の import と戻しは入れていない(下の「開いていること」)。
  - tty_report の期待: 3 つの head(DP-2 は 144 Hz)、自分で終わる。全部の head の kokeWM の取りこぼし(CPU と GPU。3 の 52)が 0 であることを条件にする(基準線の 1 つ目の行が ok / FAIL になる。0 でなければ Z15。2.4)。全部の head の期待のフリップが 1 つ以上あることも条件にする(なければ 0 は何も言わない)。late-commit は数えるだけで、head ごとの取りこぼしの割合も note のまま。分けられなかったもの(前のフリップか時刻がない)と窓に GPU の時刻がないものは、note「missed vblanks the split cannot tell apart」で数を出す(条件にしない。その分は stats.log の行を読む)。DP-2 の、最後の `t_render` から 60 秒の中のフレームだけの時刻の表を note で出す(2.1 の 4 はその render-commit の p99 を読む。目安 2.5–3 ms 以下。条件にしない)。
  - s7a-ime: s6-ime と同じ写しの道の fcitx5-skk で foot だけに打ち、候補の窓を DP-2(1.5)と DP-4(1.0)で見て、`kokectl ime restart` の後にもう一度打つ(tty_report の期待は s6-ime と同じ IME の起動し直し)。メモの窓あり、上限 900 秒、終了のバインドで終わる。
  - tty-run.sh の要約: head ごとの取りこぼしの内訳を、M2 の w8 の「描き始めが 1 refresh 以上遅れたか」から、tty_report の `misses` と同じ分け方(late-commit、kokeWM の CPU、kokeWM の GPU、分けられないもの、窓に GPU の時刻がないもの)に替え、最後に全部の head の同じ内訳と kokeWM の数の行を出す。VT の上で s7a-baseline の結果がすぐ読める。期待のフリップの数え方は前と同じく tty_report と少し違う(modeset の次のフリップを数えない、resume のときに待っていたフリップを除かない)が、同じ取りこぼしなら同じ原因になる(e2e の試験が同じ stats を両方に通して比べる)。
  - desktop-fingerprint.sh: プロセスの事実(fcitx5、Xwayland、satellite、PipeWire、WirePlumber、portal)を、環境の `XDG_RUNTIME_DIR` がユーザーの `/run/user/<uid>` か未設定のものだけにした。並べて走る e2e と testkit の専用の PipeWire や portal(`target/` か Sandbox の下)がデスクトップの差に出ていたため。外した数と名前は標準エラーに出し、指紋には入れない。environ の読めないものは残す。(R の R-04 から、外すのは `XDG_RUNTIME_DIR` が本体の作業木の `target/` の下のものだけ。`/tmp` やほかの実行時ディレクトリの本物のプロセスは差に出る。m3-codex-review)
  - 開いていること: (1) 9.3 の s7a-baseline の残り(サービスが起きる、fcitx5 の継いだ fd、環境の import と戻し)。tty-run.sh の実行は専用のバスと runtime のディレクトリで走るので、`[session] import_environment` は本物の systemd のユーザーのマネージャに届かない(届かせるなら S7 の形 (b) と同じ扱いが要る)。別の実行にするか、U4 の記録で足りるとするかを決める。(2) DP-2 の終わりの 60 秒の表の目安(2.5–3 ms)を条件にするか。(3) 合成器のせいの取りこぼしの条件が、分けられなかったものを 0 に数えてよいか(今は note)。

M2 の Codex の見直しから(`docs/design/m2-codex-review.md` の 9.3):

- s7a-baseline: 1 つのマウスのクリック、ドラッグ、Mod+ドラッグがいつもどおり効く(B4-04 の seat の数。タッチパッドとマウスで左ボタンを重ねて押す確かめは任意)。kokectl が答え、サービス(fcitx5、ポリシーのホスト、satellite、`[[startup]]`)が起き、fcitx5 の `/proc/<pid>/fd` に 0–2 と自分のもののほかの継いだ fd がない(B5-07。M2 の波 2)。環境の import と戻しが通る(kokewm.log の「imported the environment variables=7」と、終わった後の `systemctl --user show-environment`。systemd の値だけの引用を読む B10-X1 は M2 の波 2 で直した)。
- s7a-lost: tty-run.sh の 40 秒ごとの注入の背景のループは、B10-03 の直し(止めるときに待っている手順も終わらせる)を受け継ぐ。
- 任意の分: DP-4 のポートに別のモニタを挿し、scan の時間と点いた mode を見る(B3-07)。

### 7.2 S7(TTY。CP-M3-2 と全部の e2e の後。形は決めること 8)

S7-1(キャプチャの芯、60 分)と S7-2(残り、30 分)に分ける。日を分けてもよい。

**S7-1**

| 実行 | 内容 | 見ること |
|---|---|---|
| s7-obs | OBS を使い捨ての設定で起動する: `XDG_CONFIG_HOME=<run>/obs-xdg obs --multi --disable-shutdown-check --profile s7 --collection s7`(ユーザーの `~/.config/obs-studio` は読まない)。用意する profile は canvas と出力が 3840x2160 の 60 fps、エンコーダは `obs_qsv11_v2`(QSV の H.264、CQP。ユーザーが普段使う QSV に合わせ、CPU のエンコードの遅れを避ける)、録画の先は `<run>/obs/`。xdp-gnome の PipeWire の画面キャプチャで DP-2 を 10 分録る。OBS の起動し直しを 1 回、kokeWM の起動し直しを 1 回(実行を分けて。3 回ずつは e2e) | `kokectl debug capture` の数(missed 0、合成器のせいの取りこぼし 0)、restore token でダイアログなし。OBS の統計(描画の遅れで落ちたフレーム、エンコードの遅れで飛ばしたフレーム)をメモに写し、受け手の落ちと kokeWM の `missed_frames` を分ける |
| s7-cursor | メタデータと埋め込みのカーソルで OBS の録画を見る。見終えたら録画を消す(7.3) | 二重のカーソルがない |
| s7-webrtc | Chromium(使い捨て)で手元の `getDisplayMedia` のページ。画面、窓(別の workspace の窓も)、窓を DP-2 と DP-4 の間で動かす | 映像が流れる。ページが出す幅と高さ、受けたフレームの数、大きさが変わった回数をメモに写す(大きさの再交渉が 0) |
| s7-grim | 設定のバインドで `grim -o DP-2 <run>/grim/out.png` と、`kokectl debug toplevels --focused` で取った ID の `grim -T`。スクリーンショットの portal を 1 回。PNG は見終えたら消す | PNG、カーソルの有無 |

- 10 分の 4K60 の録画は数 GB(推論 4–8 GB)。始める前に空きが 60 GB + 10 GB あるかを事前の検査で見る。

**S7-2**

| 実行 | 内容 | 見ること |
|---|---|---|
| s7-hdr | `outputs=60hz` の別の起動(s6-hdr-on と同じ)。`hdr on`(`--save` なし)、OBS で取る、`hdr off` | clip した SDR が流れる、WARN が 1 回。注(2026-10-21、M5b の W3。ADR-010 の追記「M5b の W3」): HDR の窓(`H_w > 1`)がなければ clip した SDR(M3 とバイトまで同じ)で、WARN と `hdr_clipped` は SDR の白を越えうる窓の内容(色を管理する窓か半精度の窓)を clip したときだけ(SDR のアプリだけなら WARN なし)。HDR の窓が見える間と 1 秒の後まではトーンマップした SDR(白 243 ± 1、`hdr_tonemapped_frames`)。M5b の受け入れは s10-capture |
| s7-wtype(1 分) | ユーザーが foot で `wtype 'abcあいう'` を打つ(R5。エージェントは打たない) | 文字が正しい、IME の VK の道が変わらない |
| s7-suspend(任意。R3 を作ったとき) | `systemctl suspend` を 3 回 | 眠る前の出力の消灯と残ったフリップ 0、起床の要約。時間が足りなければ M4 のセッションへ |
| s7-xdpw(任意) | `kokewm-portals-wlr.conf` に替えて(手順書のコマンドでユーザーが)OBS を 1 回 | 戻り道が動く |
| s7-vesktop(任意。決めること 4) | vesktop(vesktop-electron-git)の Go Live。自分だけのサーバーかテストのチャンネルで、画面には試験の模様だけ | 共有が始まる |
| s7-hang(決めること 3。S7 の最後の独立した実行。`RealLoss::Rebuild` の受け入れの関門) | 下の条件で、試験の道具が 15 秒で自分で終わるループのシェーダを出す。kokewm は `--debug-rebuild-real-loss` で起動する | 7.5–10 秒の停止の後に kokeWM が戻り、クライアントが生きている。kernel.log の `GPU HANG`、`wedged`、`banned` の数、ロストの有無、黒い時間を要約に出す。tty_report の S7 の受け入れの行(2026-12-10 の注: S7 は回さない(J-5122)。既定はユーザーの決定で S7 なしに `Rebuild` になった(J-12539)) |

- s7-hang の条件(R4):
  - 始める前に手順書で確かめる: どのアプリにも保存していない作業がない。OBS とブラウザを閉じた(開くのは foot、gtk4-demo、mpv の testsrc2 だけ)。最悪は GPU が wedged になり再起動が要る。他の GPU のクライアントもロストしうる。
  - tty-run.sh は、ユーザーがその場で `HANG` と打つまで始めない。エージェントは同意を代われない。
  - 道具は無限ループでなく、15 秒で自分で終わるループにする(リセットが来なくても止まる)。(2026-10-10、CP-M3-0 のユーザーの決定。見直しの C1-04 の (a)、12.1 の 8: 条件はこのまま 15 秒。道具は約 20 秒を狙っていたので、閉じの波(S7 の前に、見直しの R2-01–R2-03 と一緒に)で道具のパスを `hang::HANG_PASS` の 15 秒に直した。試験 `hang::tests::the_hang_pass_is_the_approved_15_s`、記録の 5.5。下の「2026-10-09 の状態」も 15 秒に改めた)
  - Wayfire が VT2 に残っている形では行わない(形 (a) なら、この実行の前に Wayfire からログアウトするか、省く)。
- **S7 は `RealLoss::Rebuild` の受け入れの関門**(Z2 の作り直しの波の計画 5 章、決めること Q6。2026-10-09 のユーザーの決定): 注入はロストの道のどの行にも届くが、本物の `VK_ERROR_DEVICE_LOST` には届かない。driver が報告したロストを作り直す `RealLoss::Rebuild` は、s7-hang で本物のロストが正しく作り直されたのを見て、Z2-R0 が ban を見つけなければ既定にする。それまでの既定は `Exit`(今と同じ終了コード 1)。s7-hang でロストが起きなければ(「loss: none」。GuC がその context だけをリセットしうる。Z2-R0 の i915 の読みでは、既定の設定ではこれがいちばんありそう: GuC が 7.5 秒で hang した文脈だけをリセットし、kokeWM の文脈には触れない。ADR-021 の「Z2-R0 の読み」)、それも結果として記録し、既定は `Exit` のまま。(2026-12-10 の注: S7 は回さない(J-5122)ので、この関門は来ない。ユーザーが S7 なしで既定を `Rebuild` にした(J-12539。ADR-021 の追記「本物のロストの既定を Rebuild に」)。`Exit` は `--debug-exit-on-real-loss` が選ぶ)
  - tty_report の行 `S7 acceptance of RealLoss::Rebuild: accepted (…)` / `not accepted (…)`。受け入れるのは、どのロストも `gpu recovered … outcome=lost-retired devices=1` で作り直され(driver が報告し、カーネルが退かせたロスト)、どの head もその後に描いたフレームをフリップし、終了コードが 0 のときだけ。道具が最後まで走らなかったか 0 以外で終わった(`hang-tool-exit`。Codex の見直しの C4-06)、ロストがない(`loss: none`)、終了コード 1、`gpu lost too often`、作り直されないロスト、`gpu recovered` の `n` が実行の中の順番でない、注入の `outcome=idle`、`devices` が 1 でない、フリップしない head、負の黒い時間は受け入れない(理由を並べる)。判定の型は `crates/kokewm/tests/e2e/tty_report/device_loss.rs` の `S7Acceptance`。
  - (2026-10-09 の状態) 判定、s7a-lost、s7-hang が入った。s7-hang は、作業者の中で権限の仕組みに止められた後、ユーザーが同じ日に進めてよいと決めた。入ったもの:
    - koke-render の feature `s7-hang` の道具: `hang::BoundedLoop` と `hang.frag`(上限 2^29 回で自分で終わるループ)、例 `s7_hang`。`--confirm HANG` と `KOKEWM_S7_HANG_RUN` がそろわなければ断る。温めのパスと校正の後、約 15 秒(`hang::HANG_PASS`。長さはここ 1 か所。2026-10-10 のユーザーの決定、C1-04 の (a))のパスを 1 回出し、fence の状態と時間(パスそのものの長さと並べて)、デバイスがロストしたかを出す。最後の行 `result=<name>`(`hang::HangOutcome`)はパスの終わり方で、道具はその終了コードで終わる: fence が signal した `ended` だけが 0、submit できなかった `not-submitted` は 3、時間内に signal しなかった `not-ended` は 4、待ちが失敗した `wait-failed` は 5(パスの前の失敗は `result=` なしの 1、断りは 2。2026-10-10、Codex の見直しの C1-03)。hang のパスの submit、待ち、`result=` の行、終了コードは `hang::run_pass`(submit と待ちの closure と書き出し先を受ける)が持ち、例の `main` はその返り値で終わる(R2-03。偽の closure の単体の試験)。
    - tty-run.sh の実行 `s7-hang`: 1 人で回す(他の実行と並べると断る)。事前の検査は、Wayfire がログアウトしている(ユーザーのどの Wayland のセッションも生きておらず、ユーザーの Wayfire と OBS のプロセスもない。デスクトップの VT は問わない)ことと、道具がビルドされ、被験体と同じ木の ID を埋め込んでいること(被験体と同じく `grep -F`。道具は `HANG` の前には走らせない。2026-10-10、Codex の見直しの C4-04)。ユーザーが `HANG` と打ったときだけ始める: その答えが実行の名を `hang_confirmed` に残し、`start_hang` はその実行でなければ何も起こさない(起こせなければ実行を始めない)。最悪の場合(GPU が wedged のまま再起動が要る、GPU の他のプログラムもロストする、保存していない作業)をその場で示す。kokewm は `--debug-rebuild-real-loss` で、foot(hang.log を出す窓)、mpv の testsrc2、gtk4-demo と起動する。(2026-12-10 の注: この旗の選ぶ `Rebuild` は既定になった(J-12539)が、実行は今も旗を渡す)kokewm が listen してから 60 秒後に道具を 1 回、kokewm と同じ Vulkan の loader の設定で、150 秒の上限(その後 KILL)をつけて走らせ、その報告と、30 秒後までの kokewm のロストの行(`gpu lost`、`gpu recovered`、`gpu lost too often`、`gpu recovery failed`)を hang.log に残す。道具の `timeout` の PID と開始の時刻を `hang-tool.pid` に(道具の前に、`timeout` に exec する subshell が自分の PID と開始の時刻を書く。2026-10-10、M3 の波 2 の統合: 起こした後に外から読むと、すぐ終わった道具は回収された後で開始の時刻が空になることがあった)、道具の終了コードを `hang-tool-exit` に、自分で終わった driver の終了コードを `hang-driver-exit` に書き、実行はどちらも 0 のときだけ通る(tty_report も同じく FAIL にする。2026-10-10、Codex の見直しの C4-06)。実行の終わりの `stop_hang` は driver を止め、残った道具は `hang-tool.pid` の PID が同じ開始の時刻のプロセスのときだけ止める(名前では止めない。C4-03)。止めるのは、先に開いた pidfd で開始の時刻を照らした後、その pidfd への TERM で、番号では送らない。pidfd が使えなければ止められなかったと hang.log と標準エラーに書く(R2-01)。要約は道具の終わり方と、kernel.log の `GPU HANG`、文脈のリセット、チップのリセット、その失敗(wedged)、ban の数を出す(Z2-R0 の i915 の読みで道 A と道 B を分ける)。道具は温めのパスと、何もしないパスの最短と、150 ms までの校正で回数を決め、約 15 秒を狙う(7.5 秒のプリエンプトの時間切れの 2 倍。シェーダの上限は公称で約 26 秒)。公称から 1.5 倍より外れた速さ、7.5 秒より前に終わったパスは警告する。
    - 道具のビルドは被験体と同じ木で、同じビルドの ID をつけて: `KOKEWM_BUILD_ID=$(scripts/tty-run.sh --build-id) CARGO_TARGET_DIR=target/tty-subject cargo build --offline --locked --profile session -p koke-render --features s7-hang --example s7_hang`。道具は ID を `option_env!` で埋め込み、報告の最初の行 `s7-hang build=<id>` に出す。
    - tty_report は s7-hang の S7 の受け入れの行を注として出し、ロストの有無で実行を失敗にしない(「loss: none」も結果。ただし道具が最後まで走って 0 で終わったときだけ。C4-06)。WARN `gpu lost` は s7a-lost と s7-hang でだけ許す。
    - 門: `check-gpu.sh` と `check.sh` はどの引数でも `s7[-_]hang`(大文字小文字を問わない)を終了コード 2 で断り、`check-gpu.sh` は名を出さずに例をビルドしてしまう `--all-features` も断る。`check-deps.sh` は koke-render の外のマニフェストが feature `s7-hang` を名指すと FAIL にする。どの門も道具をビルドも実行もせず、GPU の試験で走るのは 1 ms で自分で終わる短いループの L3(`the_bounded_loop_shader_ends_by_itself`)だけ。ループの純粋な試験(同意、校正、上限、シェーダの組)は `check.sh` の単体の試験で走る。エージェントは道具を走らせない。
- 記録: キャプチャの数、出力ごとのパスの時刻、ホストの RSS(Roslyn の後)、台帳。

### 7.3 証拠(R6)

- 置き場は `docs/research/evidence/m3-s7a/` と `m3-s7/`(U5 は `m3-u5/`)。入れないものは M2 と同じ: `env.txt`、`rt/`、使い捨てのプロファイル、`kernel.log`、`state-*`、`session-*`、`desktop.log`、`dbus.log`、スクリプトの写し、pid(`docs/research/evidence/m2-s6/README.md` の一覧)。
- さらに入れないもの: OBS の録画、grim と portal の PNG、OBS の設定(restore token を含む)、Chromium のプロファイル、ポリシーの写しのソース、`policy-status.json`。入れるのは数、大きさ、sha256 だけ。
- キャプチャする間に画面に出すのは試験の模様だけ: mpv の testsrc2、vkcube、決めた文の foot、手元の試験のページ。メールやチャットの窓は出さない。
- 録画と PNG は実行のディレクトリに書き、見終えたら消す(cleanup の一覧に入れる)。
- ログは 3 の 51 の規則(題、token、IME の文字列を書かない)。

### 7.4 U5(任意。ネストのホットリロード、15 分。R16)

- `scripts/nested-run.sh --interactive` で Wayfire の中の kokeWM を使い、セッションの `--config-dir`、`--state-dir`、`--cache-dir` の `policy/` の写しで、ユーザーが普段のエディタでバインドを 1 つ変えて保存、誤りを入れて保存、直す。TTY は要らないので S7 から外した。
- 見ること: 効くまでの時間、状態のファイルとログの誤り、前の世代が動き続ける、エディタの一時ファイルの扱い、隔離の印と last-good が書かれた(A3)。
- 2.2 の 8 は xunit と e2e で満たすので、U5 は関門にしない。

## 8. リスク

| リスク | 影響 | 対策 |
|---|---|---|
| xdp-gnome 50 が kokeWM の Mutter の面で崩れる、Arch の更新で振る舞いが変わる | 高 | X5 を先に(本物の mutter の introspection と記録)、xdpw の暫定の経路、契約の e2e で大きく落とす、試した版を ADR-024 に記す、更新の保留(決めること 10) |
| ロストの作り直しが漏れる(古いデバイスが Smithay の表やキャッシュで生き残る)、ANV が作り直しを許さない | 高 | デバイスの世代、`VkTexture` の弱い参照、ロストの後の破棄、`gpu.devices`、commit しない surface つきの 100 回、止める点の戻り道(2.4) |
| ロストの作り直しで KMS が落ちる(CRTC が消え modeset)、作り直しが失敗して黒い画面のまま | 高 | KMS の鎖を残す、FakeKms の modeset 0、作り直しの失敗と 10 秒の規則で終了コード 1 |
| 本物の hang で GPU が wedged になり再起動が要る、他の GPU のクライアントもロストする | 高 | s7-hang の条件(保存のない作業、OBS とブラウザを閉じる、その場の `HANG`、15 秒で自分で終わるループ、最後の実行、Wayfire を残さない) |
| GPU の試験の hang がユーザーの Wayfire と GPU のアプリ(OBS、ブラウザ、VR)を巻き込む。重い e2e がユーザーの VR や配信のフレームを落とす | 中 | 3 の 42 の門(fence の待ち 2 秒、新しいシェーダは小さな L3 で先に、`target/locks/no-gpu`、10 分の e2e は S7 の前だけ)、1.2 の注 |
| キャプチャで出力が取りこぼす | 高 | 相乗りの encode、パスの時刻で分ける(3 の 52)、基準線を S7a で先に、Z15 |
| 隠れた窓のキャプチャが約 1 fps になる | 中 | キャプチャの時計で callback に答える(3 の 12)、L2 と e2e |
| OBS / Chromium が DG2 の修飾子を受けない | 中 | 4_TILED と LINEAR を先に、memfd に落ちる、道をログに |
| カーソルを出す変更で画素が変わる | 中 | ±1 コードのゴールデン、ADR-009 の T4 の明るさの関門をそのまま通す |
| ホストの中のコンパイルが期限を外させる | 中 | 専用のスレッド、`concurrentBuild: false`、nice、X4、子プロセスへの逃げ |
| 利用者のコードがホストを落とし続ける | 中 | 印と隔離(pending の状態の表)、0 の終了を失敗に、75 の約束、見張りを kokeWM の切断より下に |
| パッケージの更新で last-good やコンパイルの参照が版ずれする | 中 | last-good はソースのハッシュ、参照は読み込んだアセンブリから(3 の 30–31) |
| 試験と開発の実行がユーザーの設定、状態、バス、PipeWire を汚す(zbus と PipeWire は環境がないと本物のソケットに落ちる) | 高 | アドレスの明示と Fixture の拒否(3 の 47)、`--state-dir` と `--cache-dir` の明示、写さない、Sandbox、fingerprint の新しい事実 |
| 専用の PipeWire / WirePlumber がユーザーの音の装置やカメラを開く(専用のバスでは ReserveDevice1 の予約が見えない) | 高 | 最小の設定、monitor を切る、fd の検査、fingerprint(3 の 48) |
| Mutter 互換の D-Bus の面をバスの上のどのプロセスも呼べる、Screenshot がファイルを上書きする | 中 | portal の backend にだけ答える、上書きしない書き込み(3 の 46) |
| 私的なもの(画面、題、restore token)がログと証拠に残る | 高 | 7.3 の規則、zbus のログの上限、題の印の e2e(3 の 51) |
| 通知がユーザーの通知のサービスに拾われる、通知のサービスの起動が呼び手を止める | 中 | 既定は切(決めること 9)、切り離して 2 秒で打ち切る、S7 は専用のバス |
| S7 で Wayfire と portal を取り合う、Wayfire に戻った後の portal が kokeWM の環境のまま | 中 | 決めること 8 の (a)(専用のバス)、(b) なら前後の `systemctl --user stop 'xdg-desktop-portal*'` |
| D-Bus の名前が GNOME の helper や同じユーザーの他のセッションとぶつかる、kokeWM の再起動を xdp-gnome が越えない | 中 | 名前は `DO_NOT_QUEUE` で、取れなければ面を外す、X5 の標準のサービスのディレクトリの実行、P7 の起動し直しの順(2026-10-09、X5: kokeWM の再起動を xdp-gnome は越えず、xdg-desktop-portal も起動し直す。xdp-gnome は起動で gnome-control-center の GlobalShortcutsProvider と at-spi を起こす。`org.gnome.ScreenSaver` と `org.gnome.Shell` は取らない。2026-10-10 に CP-M3-0 で確定した) |
| Codex の見直しが上限で止まる、量が多く暦が延びる | 高 | M2 の見直しを subsystem ごとに分け、済んだ範囲と残りを `docs/design/` の見直しの記録に残す。M3 は CP ごとに小さく出す。止める点(2.4)と決めること 11 |
| Smithay の上げで IME が壊れる | 中 | 上げだけのコミット、IME の e2e、止める点 |
| 新しい依存のライセンス(MPL、GPL-2.0-only の選択肢)と unsafe の広がり | 低 | ライセンスの検査、adapter の表、unsafe の場所の検査、ADR-007 と ADR-014 の追記 |
| ディスクが尽きる(94 %、空き 112 GB) | 中 | 名指しの整理、作業者の上限、2 段の下限、S7 の録画を消す |
| e2e が遅くなる | 低 | 煙と全部の 2 段、headless のバックエンド |
| 範囲が §8 の 5–7 週から大きく増えた(第 1 版で M3 は 20–23.75 週) | 高 | 削る順(2.4)、CP、予備、暦の期限の知らせ |
| 契約 v2 の設計が M4 / M6 で崩れる | 中 | 1 回で設計、同じパッケージの足し算、機能の段の版、凍結した handshake、宣言の寿命、SDK の公開 API を保つ、v1 を M4 まで受ける |

## 9. 見積り

| 段階 | 集中作業 |
|---|---|
| M3-0 準備(Z1–Z14) | 7.25–8.85 週 |
| Z15 基準線の直し | 0–1.5 週(S7a 次第。要るなら 0.5–1.5) |
| C キャプチャ(C0–C4) | 5.85–7.1 週 |
| T toplevel | 0.6–0.85 週 |
| P ポータル(P1–P7) | 4.75–5.75 週 |
| H ホットリロード(H1–H5) | 4.25–4.75 週 |
| K2 置き場 | 0.5–0.75 週 |
| R 持ち越し(R1–R5) | 2.75–3 週 |
| Z5b、Z7b(M3-0 から回した実装) | 0.5 週 |
| S 受け入れ | 0.75–1 週 |
| 計 | **M3-0 は 7.25–8.85 週(+ Z15)+ 予備 0.5–1 週、M3 は 20–23.75 週 + 予備 1.5–3 週** |

- M2 の Codex の見直しから足した Z1 の B2-02 と B6-06 の patch、Z12 の R-03、Z16、R2b、R4b は、仕分けの暦の見積り(B2-02 は 1 日ほど、B6-06 は 0.5 日、Z16 は 0.5 日、R2b は 0.75–1 日、R4b は 0.5–0.75 日。R-03 は見積りもない)しかなく、上の週の表と計に入れていない。2026-10-09 に足した Z17(0.1–0.25 週)、Z18(0.1–0.25 週)、Z19(0.25–0.5 週)も、上の表と計に入れていない(合わせて 0.45–1 週)。M3 の計画を見直すときに数え直す。
- 第 0 版からの差: M3-0 は +0.25–0.85 週(Z2 の古いデバイス、KMS、組み合わせで +0.75、Z8、Z11、Z12 の増え。Z5 と Z7 の実装を M3 へ、Z9 を 0、Z10 の済んだ分を引いた)。M3 は +3.25–4.75 週(C0 のタイル、C2 の読み戻しとロスト、C3 の時計、C4 の印、T1 の toplevels、P2 の境、P5 の unsafe とロスト、H1 の SDK の切り離し、K2 の stage、R1 の自前、Z5b と Z7b)。
- 設計書の M3(5–7 週)から M3 の中で増えた分は約 15–17 週。主なもの: ホットリロード(新しい求め)、M2 からの持ち越し、Mutter の 6 つの面と PipeWire を数え直した分、窓のキャプチャの自前のオフスクリーンと時計(M4 のプールの前)、カーソルのタイル、GPU からの読み戻し、toplevel、xdpw の暫定、K2。
- 予備を使う枝: 直しの波 1b(M3-0 の予備)と 5(M3 の予備)、X5 が崩れて Mutter の面を合わせ直す、ロストの作り直しの漏れや ANV の振る舞い、Z1 の当て直し、DG2 の修飾子が通らず memfd を速くする、X4 で子プロセスのコンパイルにする。
- エージェント: M2 の計画の較正(集中作業 1 週あたり 4–5 時間)に、kokewm-core の衝突の 20–30 % を足して(m2-plan 9 章と同じ)、M3-0 は 35–58 時間、M3 は 96–155 時間。
- 暦: M2 は計画の 16.25–22 週を、計画(2026-10-03)から U4(2026-10-07)まで暦 4 日で作った。この 4 日は S5a、S5、S6a、S6b と CP のレビュー 8 回(各 3 人と敵役)を含むので、その割合(集中作業 1 週あたり暦 0.18–0.25 日)はセッションとレビューを含む値として使い、セッションを別に足さない。M3-0 は暦 1.5–2.5 日(S7a を含む)、M3 は 3.5–6 日(S7 を含む。推論)。M2 を閉じる作業(U4 の判定、ADR、Codex の見直しと直し、マージ)はこの割合に入っておらず、M2 は計画から main まで 8 日以上かかる。
- 律速はユーザーの時間: S7a、S7、決めることの往復、Codex のレビュー。暦の目安: M2 を閉じる(Codex は 10-11 00:04 から。見直しと直しに 1–3 日)→ M3-0 は見直しの後(10-13〜14 ごろ)から → S7a → M3 → S7 → 閉じる。セッションの日時と Codex の上限で動く(決めること 11)。

## 10. ADR と文書

- **ADR-006(新、M3-0)時間モデル**(草案は 2026-10-09): MonoTime、sim clock の step と sample、目標の提示時刻は `FrameClock` の出力(`FrameClock` と `callback_due` そのものは M2 の ADR-019)、出力ごとのサンプル、suspend の clamp、1/240 秒の格子、ネストと headless の目標、M5a の予測で変わらないこと。実装は M3 の Z5b。
- **ADR-010(新、M3-0 で草案、M3 で確定)キャプチャのスケジューリング**(草案は 2026-10-09): 相乗り + capture-only、窓は独立、待たない、輪、`CaptureHistory`、シンクのトレイト `FrameSink`、キャプチャ中の窓の frame callback(3 の 12)、GPU から shm への読み戻し、ロストの間のキャプチャ、カーソルのタイル(ADR-009 決定 5 を閉じる)、HDR の clip(`OutputColor::Sdr`)、`ClientCaps` のビット、`wm::export`。
- **ADR-021(新、M3-0)デバイスロストからの復帰**: デバイスの世代と `StaleDevice`、作り直す持ち主と順、古いデバイスを落とす(`VkTexture` の弱い参照、ロストの後の破棄、`gpu.devices`)、`GpuPoint` の待ちの一覧と `initial_value`、KMS の鎖を残す、全出力の無効化(ADR-011 決定 6)、失敗と 10 秒の規則、クライアントのバッファ、飛んでいたもの、ループの守り、注入の入口と旗、試用中の印の設計(実装は M4)と状態の置き場。草案(2026-10-09)で、2026-10-10 に CP-M3-0 で確定した(承認済み。12.1 の 1)。
- **ADR-022(新、M3-0 で設計)ポリシーの契約 v2**(草案と `docs/design/policy-v2-proto-sketch.md` は 2026-10-09): 同じパッケージの足し算と機能の段の版、凍結した handshake の形(field 1 を残し `min_version = 3`)、範囲は両側、deprecated で消さない、宣言の寿命(`ResetDeclarations`、stand-in の置き場)、SDK の公開 API、差分の World と群、アニメーションと効果、閉じる規則の表、UI の木の役割、workspace の群、toplevel の要求(`PolicyWindowId`)、スナップの区域(スナップの逸脱をここで正す)、デコレーションカーソルと `DeclareImage`。ADR-018 の「丸ごとの再送」と「完全一致」を置き換える。
- **ADR-023(新、M3)C# のポリシーのソースとホットリロード**: Host、Compiler、Launcher の 3 つ、世代、ID(上位 16 ビットの世代)、例外、印と pending の状態の表、終了コード(0 と 75)、見張り、コンパイルの場所、参照(読み込んだアセンブリから)、キャッシュと last-good(ソースのハッシュ)、`watch`、誤りの知らせ(通知は既定で切)、場所の環境変数、§6.11 の「インプロセスの .NET」の範囲の読み方。
- **ADR-024(新、M3)ポータルと D-Bus の面**(草案は 2026-10-10、P2 と P3。残りの面、呼び手の境、xdpw の暫定、portals.conf、logind は P1、P4–P7、R3 が足す): zbus のスレッド、面ごとのトレイトと `Reply<T>`、逆向きの知らせ、名前の順と `DO_NOT_QUEUE`、`Ready`、面の設定、Mutter 互換の 6 つの面と Shell.Screenshot のメソッドごとの扱い、呼び手の信頼の境と Screenshot の書き込み、試した xdp-gnome の版、Mutter の定義の出どころ(X5)、xdpw の暫定、portals.conf、logind、アドレスの明示。
- **ADR-025(新、M3-0 の Z1)Smithay の上げの周期**: ADR-002 の決定 2(2–4 週ごとの上げと週次のカナリア)を、マイルストーンの始めごとの上げに置き換える(3 の 2。2026-10-09 のユーザーの決定)。番号は ADR-021–024 の次の空き。草案(2026-10-09)で、CP-M3-0 で確定する(12.1 の 2)。2026-10-10 に確定した(承認済み)。ADR-002 は「一部置き換え済み」にした。
- **新しい ADR(M3 の H4)監督の終了と起動の終わり**: ADR-020 決定 1 の終了(SIGTERM だけ)と起動の終わりの定義を、B5-03 と B5-04 の形に置き換える(ADR-020 の Codex の見直しの追記の 12。2026-10-09 のユーザーの決定)。2026-10-10: まだ書いていない(H4 の残り。B5-03、B5-04 と一緒に書き、ADR-020 の追記 M3 の H4 の終了コードの写像をここへ移す)。
- 追記: ADR-001(3 の 45、Mutter の定義の出どころ)、ADR-002(3 の 1)、ADR-005(キャプチャのキー、`gpu.devices`、`capture.readback`、作り直しの基準線)、ADR-007(adapter の表、M3–M6 の依存、ライセンスの検査、png、sha2、async-channel)、ADR-009(決定 5 を閉じる。カーソルのタイル。M5a のカーソルプレーン。Z17 で決定 4 の関門にカーソルが戻ったこと)、ADR-011(キャプチャのバッファの年齢、ロストの後の全出力の無効化)、ADR-012(Z18 で照合の追記の 2 の食い違いが閉じたこと)、ADR-013(headless のバックエンド)、ADR-014(作り直しとデバイスの世代、`mark_lost`、timestamp の query、koke-pipewire の FFI の境、`ShmBuffer::write_rows`。実行時のシェーダはまだ変えない。Z19 で補助のコマンドが `posix_spawn` になったこと)、ADR-016(logind)、ADR-017(wtype の keymap)、ADR-019(キャプチャ中の窓の frame callback)、ADR-020(置き場と既定、`Dirs`、`--state-dir`、`--cache-dir`、`--data-dir`、`--lib-dir`、ホストの場所の環境変数、`ClientCaps` の `CAPTURE`、`TOPLEVEL_LIST`、`PORTAL_DIALOG`、security-context、終了コードの約束と `ExitKind::RestartWanted`、`--debug-allow-gpu-lost`、zbus のログの上限、Z19 の補助のコマンド)。
- `docs/adr/README.md`(未作成の表から ADR-006 と 010 を外す。2026-10-09 に済み)、`docs/architecture.md`、設計書 v0.5 の注(§0 のスナップの逸脱、§5.1 と §5.2 の書き換え(dbus → koke-dbus、capture のシンクのトレイト、kokewm-core の外部の依存から zbus と pipewire を外す。A15)、§6.4 の xdpw の暫定、§6.5 の HDR の clip(§6.5 の「HDR の出力なら SDR へトーンマップする encode」を M5b まで置き換える)とカーソルのタイル、§6.11 のホットリロード、§8 の M3-0 と M5a / M5b と見積り(13 章の表と M3-0〜M6 の合計)、§9 のデバイスロスト)。

## 11. 後に回すこと

- **M4**: 契約 v2 の段 2(差分の World、アニメーション、workspace の群、スナップの区域、宣言の Reset)。`SizeClassPool` で窓のキャプチャのオフスクリーンを置き換える。試用中の印 `trial/` の実装(3 の 6)。ブラーの backdrop をカーソルの動きで取り直さないことを確かめる(3 の 10)。
- **M4 の後(乗り換えを決めた後)**: 三方比較の更新、`kokectl defaults status|diff|reset`、PKGBUILD か install のスクリプト、`/usr/share/wayland-sessions/kokewm.desktop`、`/usr/share/xdg-desktop-portal/kokewm-portals.conf`、`/usr/share/licenses/kokewm/`(Google.Protobuf、Roslyn、Smithay と crate の表記)、`XDG_CONFIG_DIRS`(`/etc/xdg/kokewm`)の層。
- **M5a**: キャプチャ中に直接スキャンアウトを止める(不変条件は M3 で書く)、カーソルプレーン。
- **M5b**: HDR の出力のキャプチャのトーンマップ(M3 の clip を置き換える)。
- **M6**: UI の木、toplevel の要求、ext-workspace、デコレーションカーソル、キャプチャ中の印(画面の表示)、Shell.Screenshot の InteractiveScreenshot、PickColor、SelectArea(UI の木の上)。
- **M7+**: RecordArea と RecordVirtual、SPA_META_SyncTimeline、wlr-screencopy(要るなら)、GlobalShortcuts の portal、RemoteDesktop と InputCapture、利用者のコードの NuGet(`#:package`)、複数のポリシーのアセンブリ。利用者の GLSL は決定 4 のとおり M4 の後(13.5)で、M7+ ではない。前提(デバイスロストの復帰とパスごとの時刻は M3-0、試用中の印と共有のレイアウトは M4)は M4 の終わりにそろう。
- **ユーザーが決めるとき**: Smithay の patch 1–5 と drm-ffi の patch を upstream に出すか(ADR-002 決定 4。drm-ffi は M2 のマージの後に決める)((2026-12-10)出さない(基本的には): ADR-002 の追記「upstream へは出さない」、judgment-log 150 章の J-12538、J-12559)、SDK と Wire と `.proto` に GPLv3 §7 の例外を付けるか(第三者が GPL 以外でプラグインを配るとき。(2026-12-10)MIT にした: ADR-001 の 2026-12-10 の追記、judgment-log J-12537、J-12547)、mozc。
- **Zoom の `XDG_CURRENT_DESKTOP=GNOME`**(§6.4): 使うときに。
- **M2 の Codex の見直しからの候補**(M3 の計画を見直すときに決める): 合成器の fd 表(RLIMIT_NOFILE、クライアントごとの fd の上限。B2-04 の後もクライアントあたり約 2050 の fd まで持てる)(2026-11-27、接続ごとの上限を入れ、開いたまま: M8 の Codex の見直し R の C6-2 の直しの後、上限の値と理由を書いた。kokeWM は起動の時に soft の上限を hard(この機械では 524288)まで上げ(judgment-log 135 章)、接続ごとに、要求に取られない fd 1024(wayland-backend の写しの patch 3)、dmabuf の面の fd 65536(16384 のバッファ)、wl_shm の pool と shm の wl_buffer と dmabuf の params と timeline と commit 前の security context と、壊した後も surface が持つバッファの fd 8192 まで。commit した security context の listener は全体で 1024。数える道の上限の和は 1 つの接続で hard の約 14 %(2026-11-28 に「1 つの接続は約 14 % まで」を改めた: 読まないクライアントへの fd 付きのイベントの送りの列と、壊した syncobj の timeline を同期の点が持つ間の fd と、源の変わるのを待つ image-copy の取り込みのフレームが持つ壊した wl_buffer(2026-11-28 に足した: judgment-log 145.4 の J-11263)には上限がなく、1 つの接続でも表を埋めうる。judgment-log 145.3 の J-11227、J-11228)。1 つのプログラムは接続をいくつも開け、接続の数にもプロセスごとの和にも上限がないので、W4 の直しの段が「閉じた」を改め、閉じるかはユーザーに聞く。judgment-log 145.3 の J-11181、J-11211、ユーザーの答え J-11131。(2026-12-10)ユーザーの答え「おすすめで」: 今のコードのまま。judgment-log 150 章の J-12542。3 つ目の道(取り込みのフレームが持つ壊したバッファ)は、W7 の J-11391 のセッションの上限(接続ごとに 64)の後も上限がない: Smithay の写しのフレームは付けたバッファをクライアントがフレームを壊すまで持ち、セッションを壊しても残る(J-12560))と、クライアントごとの shm の読みの予算(B2-UD4)。wayland-backend の rs サーバが 1 つのクライアントを WouldBlock まで読む、loop の占有の上限(B5-UD3。Z1 で読んだ(2026-10-09): Smithay の上げで wayland-backend は 0.3.17 のまま動かず、その版の rs サーバの `dispatch_events_for` は 1 つのクライアントを WouldBlock まで読み、予算はない。upstream の wayland-rs の master は取っていない。ADR-002 の追記 M3-0 の Z1 の 6)。B6-01 のように、特権のないクライアントがループを重くする道と合わせて見る。B7-02 の後に残る振る舞い(電源を切ったシリアルのあるモニタを、動いている間に別のコネクタへ挿し替えると、新しいコネクタでは点く。B7-UD1 で記録だけにした。ADR-019 の追記の 3)を消すか(消すなら hotplug の保留に「同じモニタが別のコネクタに来た」を知らせ、古い head の保留を解く)。

## 12. ユーザーに決めてもらうこと(【承認済み 2026-10-08】1–12 すべて推奨どおり)

- ユーザーの答え(2026-10-08):「全部おすすめでいいです」。あわせて、決定 4(利用者の GLSL)は「M4 の後、前提がそろってから」の読みで確かめた。ADR-017 の問い(ロックの間も緊急の組 5 つがすべて効く)も今のまま。

ここにないもの(デバイスロストの形、カーソルの置き場、HDR の clip、xdpw の暫定、zbus の executor、PipeWire のループ、契約 v2、ホットリロードの形と参照の組、置き場、削る順、e2e の段、試験の隔離)は 3 章で裁定した。7–12 は第 1 版で足した(レビューで、ユーザーの設定、システム、デスクトップのセッションに触る、またはユーザーの決定の順を変えると分かったもの)。

1. **ネットの取得**: Smithay を上げるための git の取得(と、`Cargo.lock` が変わった分の crate)を、マイルストーンの始めごとに 1 回許すか。zbus、async-channel、pipewire、png、sha2 がオフラインで解けなければ、その分も同じ 1 回に入れる。X5 で mutter の定義が読めなければ、mutter の `data/dbus-interfaces/*.xml` の取得も同じ 1 回に入れる。あわせて、Z1(上げ)を Z2(ロスト)の直前に置く順(3 の 1。決定 2 の「最初」を上げの直後と読む)でよいか。【推奨: 許す。版を固定し、以後はオフライン。決定 3 と同じ扱い。順もこのまま】
2. **S7a を置くか**: M3-0 の後の短い TTY のセッション(20–30 分)。【推奨: 置く。Smithay の上げとロストからの復帰は合成器の芯を変え、取りこぼしの基準線はキャプチャの前に要る】
3. **S7 の本物の GPU の hang の試験**: 7.5–10 秒、画面とカーソルが止まる。最悪は GPU が wedged になって再起動が要り、他の GPU のクライアントもロストしうる。(a) 7.2 の条件(保存のない作業、OBS とブラウザを閉じる、その場で `HANG` と打つ、15 秒で自分で終わるループ、最後の実行、Wayfire を VT2 に残さない)で S7 の最後に 1 回、(b) 省く(偽の注入の試験は残る)。【推奨: (a)】
4. **S7 の vesktop(Discord)の Go Live**: アカウントとネットが要る。【推奨: 任意。芯は OBS、Chromium の手元のページ、grim】
5. **キャプチャを許すクライアント**: (a) sandbox でないクライアントはすべて(security-context のクライアントは断る)、(b) kokeWM が起動したものだけ、(c) 許可リスト。【推奨: (a)。端末や設定のバインドの `grim -T` が動き、同じ uid の sandbox でないクライアントはもともと他を読める。境は sandbox】(a) では M6 まで画面に「キャプチャ中」の印がなく、portal を通さないクライアントはダイアログなしで画面と窓の題を取れる(M3 の代わりは C4 の INFO、`kokectl debug capture`、任意の印の値)。Mutter 互換の D-Bus の面は portal の backend にだけ答える(3 の 46)。
6. **skel の雛形のライセンス**: `~/.config/kokewm/policy/` に写す雛形を (a) GPL-3.0-or-later のまま(「自由に編集してよい」の 1 行を添える)、(b) MIT-0 にする。【推奨: (a)。配るときの一体のプログラムはどちらでも GPL で、(b) の得は dotfiles の公開の気楽さだけ】 (2026-12-10)skel は MIT にした(MIT-0 ではない。ADR-001 の 2026-12-10 の追記、judgment-log J-12537、J-12547)。
7. **kokeWM の portals.conf**: (a) 見本を 2 つにする。`data/kokewm-portals.conf` は M3 の終わりに `default=kde`、ScreenCast と Screenshot を gnome、xdpw 用は `data/kokewm-portals-wlr.conf`(3 の 16)。(b) xdpw を既定にし、gnome は試すときだけ。【推奨: (a)。固定の制約は Mutter 互換の portal。S7 で s7-obs と s7-webrtc が落ちたら、(b) で M3 を閉じる(2.4 の X5 の案)。ユーザーの `~/.config/xdg-desktop-portal/kokewm-portals.conf` はユーザーが手順書のコマンドで写し、エージェントは書かない】
8. **S7 の形**(7.0): (a) tty-run.sh を広げ、専用のバスとセッションごとの `XDG_DATA_HOME` と最小の PipeWire で回す(Wayfire は VT2 に残してよい。s7-hang を除く)。(b) U4 と同じく本物のバスで、Wayfire からログアウトする(前後に `systemctl --user stop 'xdg-desktop-portal*'`。restore token はユーザーの permission store に書かれる)。【推奨: (a)。ユーザーのデスクトップの状態を変えず、ログアウトが要らない。本物のバスでの振る舞いは M4 の乗り換えのセッションで見る】
9. **H5 の通知の既定**: (a) 切(`[policy] notify = false`。誤りはログと状態のファイル)、(b) 入。【推奨: (a)。本物のバスの通知はユーザーの通知のサービスに拾われ、TODO になる(1.3)。入れるかはユーザーが決める】
10. **更新の保留**: 全部の e2e から S7 まで、xdg-desktop-portal*、pipewire、wireplumber、mesa / vulkan-intel、linux、obs-studio、chromium を上げない。S7 の事前の検査が `pacman -Q` を e2e の記録と比べる。【推奨: 保留する(数日)】
11. **Codex が詰まったときの M3-0 の始め方**: M2 の Codex の見直しが 10-13 までに終わらない、または上限に当たったとき、(a) `m3` を `m2` の HEAD から切って M3-0 の波 1 を始め、main へのマージは見直しが済んでから順に、(b) 見直しが済むまで M3-0 の波 1 を始めない(波 0 の文書だけ)。決定 7 の順(M2 を閉じる → M3-0)を変えるので聞く。【推奨: (a)】
12. **取りこぼしの許容差**(2.2 の 1): (a) 10 分で合成器のせい 0(3 の 52 の分け方。late-commit は数えて記録するだけ)、(b) キャプチャの有無で合成器のせいの取りこぼしが増えない(S7a の数を上限に)、(c) 0.01 % 以下で、理由をログに。【推奨: (a)。Z15 が 0.5 週で 0 に届かなければ (b) に替えるかを聞く(2.4)】

### 12.1 CP-M3-0 で確かめること(2026-10-10。CP-M3-0 の Codex の見直しの C6-03)(【確かめた 2026-10-10】1–12 すべて推奨どおり)

本文のあちこちに「CP-M3-0 で確かめる」と書いたものを、ここに集める。上の 1–12 は 2026-10-08 に承認済み。ここの項目は、2026-10-10 にユーザーが「全部おすすめで」と答えた。各項の【】が決定と、それを入れた所。見直しの記録は `docs/design/m3-codex-review.md`(8 章)。

1. **ADR-021**(草案)の決定 1–10 と追記 3 つ(ログの行の固定、Z3、Z4)を確定するか。決定 11 の `RealLoss::Exit`(ドライバの報告したロストは終了コード 1)は S7 までの既定。CP-M3-0 の見直しで決定 1 の不変条件の文(C6-04)と決定 8 の見張りの起点(C2-01)を改めた。【確定した(2026-10-10)。ADR-021 は承認済み。決定 11 の既定 `Exit` は S7 の受け入れの関門まで今のまま。ADR-021 の追記「CP-M3-0 での確定」。2026-12-10 の注: 既定はユーザーの決定で S7 なしに `Rebuild` になった(J-12539)】
2. **ADR-025**(草案。Smithay の上げはマイルストーンの始めごと)を確定するか。決定 1 に「M3-0 は M3 の系列の始めで、M3 の本体の始めでは上げない」を足した(C6-06)。【確定した(2026-10-10)。ADR-025 は承認済み。次の上げは M4 の始め】
3. **staging の上限**(Z4): 使い回す idle の staging は 4 本、128 MiB まで、使われずに 600 の完了した submit で放す。値は作業者の選んだもの。【今の値のまま確定した(2026-10-10)。5 章の Z4 の行、ADR-005、014、021】
4. **Screenshot の書き先**(3 の 46 の X5 の注)と、**取らないバス名**(`org.gnome.Shell` と `org.gnome.ScreenSaver`。4.4 の X5 の注)。【案のとおり確定した(2026-10-10)。3 の 46 と 4.4 を書き換えた: Screenshot は `/` のない名前だけを受け、写真のディレクトリ(なければ HOME)に `O_EXCL` で書き、`$XDG_RUNTIME_DIR` は許す所から外す。`org.gnome.ScreenSaver` と `org.gnome.Shell` は取らない】
5. **portal の起動し直し**: xdp-gnome と xdg-desktop-portal の両方を起動し直し、`XDG_SESSION_TYPE=wayland` を足す(P7、X5 の README)。【確定した(2026-10-10)。P7 の行と 3 の 16 を書き換えた。Access は gnome に振らない】
6. **Z2 の見積りの超過**: 作り直しの波は計画で 2.45–2.95 作業週で、Z2 の残りの予算を超えた(5 章の Z2、2.4 の期限)。【知らせた(2026-10-10)。計画は変えずに進める(5 章の Z2 の行)】
7. **開いているもの**: S7a(7.1。S7a の準備の「開いていること」の 3 つを含む)、Z13 の状態(5 章)、Z2-R0 の ANV の半分。【知らせた(2026-10-10)。どれも開いたまま: S7a は次のセッション、Z13 は整理の記録がないまま(5 章の Z13 の行)、ANV の半分は mesa の源を読むまで】
8. **s7-hang の道具の時間**(見直しの C1-04。ユーザーの決定): 承認した条件(決めること 3、7.2 の R4)は「15 秒で自分で終わるループ」だが、道具は約 20 秒を狙い、シェーダの上限は公称で約 26 秒。(a) 道具の `HANG` を 15 秒にする(推奨)、(b) 条件の文を約 20 秒(上限は約 26 秒)に改める。【(a)(2026-10-10)。条件の文は 15 秒のまま(7.2)。閉じの波で直した: 長さは `hang::HANG_PASS`(15 秒)の 1 か所で、例 `s7_hang` はそれを使う。試験 `hang::tests::the_hang_pass_is_the_approved_15_s`(記録の 5.5)】
9. **Z14 の取り直し**: C2-02 の直しの後に `#[ignore]` の `headless_baseline` を回す許し(7.1)。【許した(2026-10-10)。取り直した(2026-10-10。kokeWM の取りこぼしは 8、4、26、late-commit 0。C2-02 は取りこぼしを原因の間で動かしていない。数と読みは 7.1、Z14 の行)】
10. **決定 20(ADR-022)は M4 で確定**: 知らせるだけ。見直しで、待つ activation の `along` の穴(C6-02)を書き足した。【知らせた(2026-10-10)。決定 20 は案のまま】
11. **マージ**: 見直しの R(39e5aaa の直しを Codex に見せる)は 2026-10-10 に済み、確かな major の R-03 と小さな指摘を直しの波 3(356adab)で直した。その直しを見せた R2 も同じ日に済み、確かな critical / major はない(minor 3 件は S7 の前に C1-04 と一緒に直す。記録の 4.8、6 章)。マージの条件は満たしたので、`main` への `git merge --ff-only m3` の承認。【承認された(2026-10-10)。`main` を `git merge --ff-only m3` で 6ab8dbd に進めた】
12. **C6-01 の前の版の履歴**(記録の 8 章の 5): 外した Mutter の名前と型の一覧は `m3` の 8bab43e に残る。【書き換えない(2026-10-10)。8bab43e は `main` の履歴にも入った。ADR-001 の追記「CP-M3-0 でのユーザーの決定」】

## 13. ロードマップ(M4、M5a、M5b、M6。1 段浅く)

| M | 集中作業(推論) | 暦(推論。M2 の割合) | 関門 |
|---|---|---|---|
| M4 効果 | 14–20 週(§8 は 8–10 週。決定 5 で WF の効果の一覧を入れ、契約 v2 の段 2、文字の組のスパイク、ミップの sampler、共有のレイアウトの変更が増えた。ブラーだけを外した) | 2.5–5 日 | S8(TTY。乗り換えの判定。決定 6) |
| M5a | 5–7 週(§8 の M5 の 6–8 週を分けた。直接スキャンアウト、装置全体の TEST、カーソルプレーンが入る) | 0.9–1.75 日 | S9(TTY) |
| M5b | 5–7 週(色のプロトコルはどれも自前) | 0.9–1.75 日 | S10(TTY) |
| M6 | 6–9 週(§8 は 3–5 週。UI の木の文字とデコレーションカーソルで増えた) | 1.1–2.25 日 | S11(TTY) |

- M3-0〜M6 の集中作業の合計は約 57–75 週(推論)。M0–M2 の分は各計画(m1a、m1b、m2)の数を足して、設計書 v0.5 の注(10 章)に書く。
- どれも、各マイルストーンの計画で数え直す。

### 13.1 M4 効果(乗り換えを決める点)

WF の `[core] plugins` から見た効果の一覧(決定 5)。`blur` は `[blur]`(method = kawase、kawase_iterations = 2、kawase_offset = 1.7、kawase_degrade = 3)があるが plugins にない。`[filters]` の節もあるが、filters の plugin は読み込んでいない(WF:117、:199)。

| WF の plugin | WF の値 | kokeWM で要るもの |
|---|---|---|
| animate(開く) | `open_animation = zoom`、`duration = 400ms circle`、`enabled_for = toplevel か focusable な x-or`。`zoom_enabled_for = unmanaged` は `zoom_duration = 0ms` | koke-anim(曲線 circle、linear、sigmoid)、VisualState → 描画のパラメータ(拡大と α) |
| animate(閉じる) | `close_animation = zap`、`zap_duration = 250ms linear` | ghost(閉じるときのスナップショット)、オフスクリーンと `SizeClassPool`、閉じる規則の表(3 の 22)。zap の見た目は M4 の始めに WF で録って確かめる |
| animate(最小化) | `minimize_animation = squeezimize`、`squeezimize_duration = 500ms sigmoid` | 頂点の格子での変形(wobbly と共有)、行き先の矩形(M6 の `set_rectangle` まで出力の下の中央) |
| animate(その他) | overlay は fade `250ms circle`、起動は `startup_duration = 600ms linear` | α のアニメーション |
| wobbly | `friction = 3.0`、`spring_k = 8.0`、`grid_resolution = 6` | §6.3 の 4×4 のばね、1/240 秒の格子、静止判定。制御点 16 個(vec2 で 128 B)は今の push constant の上限を使い切るので、共有のレイアウトと ADR-014 を変える。複数の surface の窓はオフスクリーン |
| winshadows | `shadow_color = #00000070`、`shadow_radius = 60`、`vertical_offset = 5`、`clip_shadow_inside = true`、`enabled_views = floating な toplevel`、`include_undecorated_views = false`、glow は切 | SDF の影(erf の閉形式)を**汎用の描画の操作**にする(M6 の `ui` が使う)。CSD が既定なので影が付くのは SSD の窓だけ |
| decoration(SSD) | `border_size = 3`、`title_height = 25`、`font = sans-serif`、`font_scale = 0.8`、active `#222222AA`、inactive `#333333DD`、ボタンは minimize maximize close。`preferred_decoration_mode = client` | SDF の角丸。題の文字は M6 の UI の木。M4 は文字の組の**スパイク**(cosmic-text で日本語の題を 1.5 で、CJK のフォールバック) |
| vswitch | Ctrl+Super+矢印、窓と一緒に Ctrl+Shift+Super+矢印、`duration = 300ms circle`、`gap = 20`、`wraparound = false`、4×3(`vwidth = 4`、`vheight = 3`) | workspace の群(3 の 24)、滑らせる transform |
| expo | Super+E、`duration = 300ms circle`、`offset = 10`、`inactive_brightness = 0.7`、キーで 1–9 を選ぶ | workspace の群、縮めた描画、概観の中の入力 |
| cube | Alt+Ctrl+左ドラッグ、`background_mode = skydome`(`skydome_texture` は 4K の PNG)、`light = true`、`zoom = 0.1`、`initial_animation = 350ms circle` | workspace の群、面ごとのオフスクリーン、3D の投影の pipeline、画像の読み込み(png。M3 で入る) |
| switcher | Alt+Tab、`view_thumbnail_rotation = 30`、`speed = 500ms circle` | 3D の transform、縮図。今の Alt+Tab の巡回の見た目 |
| fast-switcher | Alt+Esc、`inactive_alpha = 0.7` | 窓ごとの α |
| grid | Super+Up / Down / Left / Right とテンキー、`type = crossfade`、`duration = 300ms circle` | 古い中身と新しい中身の 2 枚の入力(オフスクリーン)、左右の半分 |
| move のスナップ | `enable_snap = true`、`snap_threshold = 10`、`quarter_snap_threshold = 50`、`snap_off_threshold = 10`、予告 `#8080FF80` と縁 `#404080CC` 3 px | スナップの区域の宣言(3 の 26)。半分、4 分の 1、上の最大化 |
| alpha | Alt+Super+ホイール、`min_value = 0.1` | 窓ごとの α |
| wrot | Ctrl+Super+右ドラッグ(2D)、Shift+Super+右ドラッグ(3D) | 任意の affine と 3D の transform |
| fisheye | Ctrl+Super+F、`radius = 450`、`zoom = 7` | 出力全体の後処理(直接スキャンアウトを失う) |
| zoom | Super+ホイール、`smoothing_duration = 300ms circle` | 出力の拡大 |
| annotate | Alt+Super+左ドラッグ、線 3 px `#FF0000FF`、Alt+Super+C で消す | オーバーレイの線(SDF) |

- 効果でないもの(command、oswitch、place、resize、window-rules、wm-actions、shortcuts-inhibit、session-lock、idle、xdg-activation、foreign-toplevel、ext-toplevel など)は M2 にあるか、M6 で扱う。`ghost` は `ghost_match` が空で何もしない。`showtouch` はタッチの装置がない。
- 土台(M4 の最初): koke-anim と koke-resource のプール(`SizeClassPool`、効果のキャッシュの二層の所有)、オフスクリーン、契約 v2 の段 2(差分の World とアニメーションと群とスナップと宣言の Reset。3 の 21–26、49)、試用中の印 `trial/`(ADR-021 の設計どおり)、SDF の角丸と影を汎用の操作に、頂点の格子と 3D の transform のための共有のレイアウトの変更(ADR-014 の追記)、ミップのある sampler(今は `max_lod = 0`)。
- ブラー(ext-background-effect、kde-blur、xray と live)は WF で読み込んでいないので削る順の先頭に置く。設計書 §8 の「live ブラー中のキャプチャでも missed 0」は、ブラーを作るときだけの条件にする。
- **M4 の削る順の案**(M4 の計画でユーザーに確かめる): 乗り換えに要るもの = animate の開閉と最小化、wobbly、winshadows、decoration、vswitch、expo、move のスナップ、grid。後でよいもの(先に削る)= cube の skydome、switcher の 3D、wrot の 3D、fisheye、annotate、zoom。ブラーは削る順の先頭のまま。
- U4 の README の足りないもの(grid の左右、方向のフォーカス、縁の吸着、expo、fast-switcher)も M4 で扱う。
- **乗り換えを決める点**(決定 6): M4 の TTY のセッション(S8)の後に、WF からの乗り換えを決める。乗り換えたとき失うもの: VRR(WF は `vrr = true`。DP-2 の 144 Hz の 60 fps の動画は 2 と 3 の refresh の間で揺れる)は M5a まで、fcitx5 のアプリごとの状態(wlr-foreign-toplevel)とタスクバーと workspace の waybar の表示は M6 まで、kanshi や wdisplays の出力の管理は M6 まで(`outputs.toml` と kokectl で代える)、色を管理する HDR のアプリは M5b まで。利用者のシェーダは WF でも使っていない(filters の plugin を読み込んでいない)ので、失うものに入らない。

### 13.2 M5a 予測のスケジューラ、VRR、直接スキャンアウト、カーソルプレーン(SDR)

- 予測で遅く描き始める(開始 = 予測の vblank −(CPU + GPU の推定 + 余裕))。GPU の推定は M3-0 のパスごとの時刻の窓の最大値。目標の提示時刻(ADR-006)は変わらない。
- VRR の OnDemand(最前面の全画面、規則、content-type。DP-2 だけ、DP SST)。カーソルだけの更新は、プレーンのときは `SKIP_CURSOR_ONLY_UPDATES`、合成のときは間引く。
- **普通のカーソルを SDR の出力でカーソルプレーンに載せる**(決定 8)。載らないとき(HDR の出力、大きさ、変換)は C0 のカーソルのタイルで合成する。
- 直接スキャンアウト(primary と overlay)、surface ごとの dmabuf feedback の tranche、キャプチャ中は止める(M3 の不変条件)、ブラーと重なる要素は underlay にしない。
- drm-rs で組む装置全体の TEST(M6 の wlr-output-management の test が使う)。
- FakeKms の組み合わせの試験: キャプチャ × 直接スキャンアウト × HDR のカーソル × VRR × ブラー。
- 受け入れの前に試すアプリを選んで入れる(gamescope は入っていない)。

### 13.3 M5b 色の管理、HDR のクライアント、YUV

- color-management-v1(bind した版に合わせた広告)、color-representation、トーンマップ(HDR の出力のキャプチャの clip を置き換える。koke-color の新しい色を足すだけ。3 の 11)、YUV(NV12、P010)の import、HDR の切り替えの使い勝手、DP-2 の 144 Hz の HDR(DSC)を見直す。どの色のプロトコルも Smithay に handler がなく自前。
- 受け入れ: mpv の gpu-next、Proton の Wayland の HDR のゲーム、Chromium は best effort。

### 13.4 M6 シェル連携

- **wlr-foreign-toplevel-management**: 一覧は M3 の `wm::export`、要求は契約 v2 の `Request::Toplevel`(3 の 25)。fcitx5 のアプリごとの状態もこれで動く。
- **ext-workspace**: M4 の群を出す。FloatingPolicy に落ちている間は最後に宣言した群を見せ、activate は Rust の組み込みの動作で受ける。
- **wlr-output-management v4 と output-power の持ち主**: 外の管理者の apply は実行中の変更(kokectl の `--save` なしと同じ。優先は 実行中 > `outputs.toml` > 自動、m2-plan 3 の 23)で、`outputs.toml` は書かない。hotplug の当て直しも実行中の変更を先に使う。HDR は wlr-output-management にないので `DesiredOutputs` の色を変えない。test の求めは M5a の装置全体の TEST(遅れたら出力ごとの TEST の意味を文書にする)。output-power の求めも実行中の変更で、組み込みの idle の DPMS は `[power] dpms_timeout = 0` で切る(swayidle を使うとき)。Smithay に handler はなく自前。
- **UI の木の既定のデコレーション**: taffy(cssparser の feature は切る)と cosmic-text、SDF(M4)、文字は (窓, スケール) ごとに CPU でラスタにしたテクスチャ(BT.709、gamma 2.2、premultiplied の RGBA8)、役割のノード(3 の 23)、:hover と transition は koke-anim。Shell.Screenshot の InteractiveScreenshot、PickColor、SelectArea もこの上で作る。
- IPC の事象の購読、kokectl の拡充。
- 受け入れ: ユーザーの設定の waybar(`wlr/taskbar` と `ext/workspaces` を足す)と wofi(`--show drun` / `run`。IME は M2 から)。wf-panel は wlr-foreign-toplevel で一覧を作るので、劣った形で動く。fuzzel と walker は入っていないので条件にしない。
- **おまけ: C# で定義するデコレーションカーソル**(決定 8)。M6 の削る順の最初に置く(ユーザーが「おまけ」と言った):
  - C# が契約 v2 の `DeclareCursor`(3 の 27)で宣言する。画像(`DeclareImage` のハッシュ)か UI の小さな木、hotspot、範囲(全体、窓、UI のノードの hover)、形(置き換えか、普通のカーソルの飾り)。クリックの波紋のような動きは koke-anim の宣言。
  - Rust が毎フレーム、C0 のカーソルのタイルで合成して描く。普通のカーソルは M5a からプレーンのまま。置き換えの間はその出力のプレーンを使わない。飾りの間はプレーンのカーソルに合成の飾りを重ねる(飾りが動くたびにカーソルの矩形を描き直す。VRR の間は間引く)。
  - HDR の出力: ブレンド空間で重ね、宣言の色は SDR(1.0 = reference white)。明るさの係数は既定 1.0 で、HDR の明るさは宣言したときだけ。
  - キャプチャ: 埋め込みのモードは飾りも描く。メタデータのモードは普通のカーソルの画像だけを送る(飾りは送らない)と文書にする。
  - ホットリロードとホストの再起動: 宣言の組の規則(3 の 49)に従う。去っている間は最後の宣言を保ち、GiveUp で普通のカーソルに戻る。画像はハッシュで使い回し、再宣言で送り直さない(3 の 27)。

### 13.5 利用者の GLSL のシェーダ(決定 4。M4 の後、前提がそろってから)

- 前提: デバイスロストからの復帰(M3-0)、試用中の印と隔離(M4 の最初の `trial/`)、遅さの見張り(M3-0 のパスごとの時刻と、M4 の効果ごとの予算。外れが続けば既定へ)、実行時のコンパイルと検査(glslc と spirv-val を子プロセスで。ADR-014 に、検査済みの語だけを受ける safe な入口を足す)、版のある ABI(prelude と epilogue を固定し、利用者は 1 関数。M4 で共有のレイアウトが落ち着いてから)、ドライバのコンパイラの落ちの隔離(短命の helper で先にパイプラインを作り、Mesa のキャッシュを温める)、ブレンド空間の約束(値を [0,1] と仮定しない、HDR でも同じ意味、時刻は目標の提示時刻)。
- 決定 4 のとおり、M3 と M4 は組み込みのシェーダとパラメータだけで、skel と `~/.cache/kokewm/shaders/` の枠も作らない。M4 の後、前提がそろってから入れる。M5a / M5b と並行に置くか、M6 の後に回すかは、M4 の乗り換えの判断(S8)のときに見積りと一緒に決める。
- M2 の Codex の見直しで、門になる `spirv_iface` を直した(row-major の行列の大きさ、Component、interface block のメンバーの置き場、Index。B1-03、B1-04、B1-06)。M3 で共有のレイアウトを使い切るシェーダは、この数え方を前提にする。組み込みのシェーダの段取りは検査してから置く(B8-02。M2 の波 2)。利用者のシェーダも同じ規則に従う。

## 14. 改訂の記録(第 0 版 → 第 1 版)

レビューの番号: F = 事実と実現性、S = 範囲と見積り、A = 設計、R = 危険とセッション。どれも源(Smithay、kokeWM、pipewire-rs と zbus の crate、WF、システムの読むだけの問い合わせ)で確かめてから採った。

**採ったもの(1 項目 1 行。場所)**

- F1 古いデバイスが Smithay の surface ごとの表と koke-gpu の遅延の破棄で生き残る: 3 の 5、4.2、Z2(+0.5 週)、2.1 の 2(`gpu.devices`、commit しない layer の surface)。
- F2 隠れた窓のキャプチャが FallbackTimer の約 1 Hz になる: 3 の 12、C3(+0.25 週)、2.2 の 2、ADR-019 と ADR-010。
- F3 encode のパスでシーンとカーソルを読めない(sampler 1 つ)、ダメージのないフレームは描かれない: 3 の 10 をカーソルのタイルに、C0(1–1.25 週)、13.2、13.4。
- F4 `GpuPoint` が装置を持たない: 3 の 5(timeline の `initial_value`)、4.2、2.1 の 2。
- F5 koke-pipewire と shm への書き込みに unsafe が要る: 4.1、Z11、ADR-014 の追記。
- F6 製品のレンダラに読み戻しがない: 4.3、C2(+0.5 週)、台帳 `capture.readback`、1.1。
- F7 注入が製品のビルドに届かない、デバッグの門がない: 3 の 7(`mark_lost`、`--debug-allow-gpu-lost`)、6.2、2.1 の 2。
- F8 Smithay の xdg_foreign の表を v1 と共有できない: 3 の 41、R1(0.5–0.75 週。自前)。
- F9 Mutter の D-Bus の XML が入っていない、permission store が試験のバスにない: 1.3、3 の 14、3 の 45、Z8、6.2、P7、決めること 1。
- F10 ホストから起動し直しを求める道がない、実行中の印を ProcessExit で消すと Exit(0) を隠す: 3 の 29、4.5 の表(コードは 75。下)。
- F11 xdp-gnome が呼ぶ Shell.Screenshot のメソッド: 1.3、4.4、P6a、11 章(M6)。
- F12 作業木で済んだもの: 1.1、1.4、2.1 の 7、Z10、3 の 40、C# の行の番号(41、62、64、66)。
- F13 handshake の field 1 と別パッケージの名前空間: 3 の 20、3 の 28、3 の 50、Z7、Z7b。
- F14 png、Roslyn の配置、`CompositorLink` の Send + Sync と std の受け手: 3 の 34、3 の 44、3 の 17、4.4(`Reply<T>`)、P6a。
- F15 小さな誤り 4 つ: 3 の 5(shm は崩れない)、1.3(自前の IM、TI、VK)、3 の 16(キーの名前)、3 の 29(世代は上位 16 ビット、n の上限)。
- S1 基準線の止める点に項目と見積りと定義がない: 3 の 52、Z14、Z15、2.4、決めること 12。
- S2 利用者の GLSL の時期の書き方が食い違う: 1.2 の注、11 章、13.1、13.5。決定 4 は「M4 の後、前提がそろってから」に統一した(ユーザーの答えた問いのとおり。統合のときに直した)。
- S3 いつ回せるかの表: 5 章の表(S7a / S7 の間は何も回さない、hang の列、kokectl と設定の行)。
- S4 M3-0 の依存と波: 5 章の依存と波 1、Z12 から偽物を外す(P2、P5 で作る)、X5 の偽の Mutter は python。
- S5 C1 の試験が R4 に依る: C1 と R4 の試験、依存 C1、T1 → R4、削る順で R4 を後ろへ。
- S6 キャプチャ中のロストとキャプチャの encode の時刻: C2、P5(各 +0.25 週)、2.1 の 3、2.2 の 10、3 の 3。
- S7 済んだ作業を数えている: Z9 を 0、Z10 を縮める、1.1、1.4、2.1 の 7、3 の 40。
- S8 試用中の印、Z5、Z7 の実装が CP-M3-0 の関門にある: 3 の 6、3 の 8、3 の 20、Z5b、Z7b、2.1 の 5–6、2.2 の 12、11 章、13.1。
- S9 決定 2 の順: 3 の 1、決めること 1、波 1。
- S10 暦の較正: 0 章、9 章(セッションを含む割合、閉じる作業、衝突の 20–30 %、M3-0 の予備)、2.4 の期限を暦で。
- S11 ロードマップに見積りと関門がない: 13 章の表、M4 の削る順の案、13.4 のおまけを M6 の削る順の最初に。
- S12 波 2 が S7a を待つ: 波 2 は CP-M3-0 の直後から、波 1 で H1–H3、5 章の作業者の数に H4 と H5。
- S13 CP-M3-1 が大きい: CP-M3-1a と 1b、CP-M3-0 の観点に置き場と試験の隔離。
- S14 項目のない求め: T1 の `kokectl debug toplevels`、Z2 の s7-hang の道具と ADR-021、S の手元のページ、2.1 の 6。
- S15 S7a が shm を測らない: 7.1 の s7a-baseline。
- S16 P6 が ScreenSaver を巻き込む: P6a と P6b、削る順。
- S17 R3 と R5 の実機の確かめがない: 7.2 の s7-suspend(任意)と s7-wtype。
- A1 koke-pipewire の unsafe の置き場: 3 の 18、4.1、Z11、ADR-014。
- A2 契約 v2 の版の形(パッケージ、段、handshake、版ずれの向き、SDK の型): 3 の 20、3 の 28、3 の 50、H1(+0.5 週)、ADR-022。
- A3 本物のセッションも `--config-dir` を渡す: 4.6(`--cache-dir`、スクリプトの明示)、7.0、7.4。
- A4 ホストに場所を渡す道: 3 の 32(環境変数、ホストは探さない)、4.5、H5。
- A5 終了コードと汎用の Supervisor: 3 の 29、4.5 の表と `ExitKind::RestartWanted`、H4、ADR-020。
- A6 宣言の寿命: 3 の 49、3 の 21、3 の 23、3 の 29、13.4。
- A7 キャプチャの境のトレイト: 4.1、4.3(`FrameSink`)、4.4(`VideoStream` の API)、6.1。
- A8 koke-dbus の境(2 つの領域、型つきの問い、逆向き、ServiceChannel の caps、答えの元、起動の順): 3 の 13、3 の 17、4.1、4.4、P2(0.75–1 週)。
- A9 デバイスの世代: 3 の 5、4.1、4.2、ADR-021。
- A10 last-good と参照の版ずれ: 3 の 30、3 の 31、H2。
- A11 データの場所の上書きと読む所: 3 の 38、4.6、K2(`target/stage`)、6.2、7.0。
- A12 置き場の小さな問題: 3 の 32(表示ごとの状態のファイル)、3 の 35、4.5(`source = "none"` と既定)、4.6。
- A13 C# の構成と Roslyn の常駐: 4.1、4.5(Host、Compiler、Launcher、`watch`)、3 の 29。
- A14 `EncodeTarget` の bool: 3 の 11、4.3、13.3。
- A15 adapter の規則の抜けと新しい依存: 4.1、3 の 44、10 章(§5.1、§5.2 の注)。
- A16 正しい終わりの後の pending の隔離: 3 の 29、ADR-023、H4。
- A17 カーソルの画像の大きさと Toplevel の ID の型: 3 の 25、3 の 27、13.4。
- R1 試験の隔離が環境を外すだけ: 3 の 47、4.1、5 章、6.4(fingerprint の事実)、8 章、Z12。
- R2 専用の PipeWire が装置を開く: 3 の 48、6.2、8 章。
- R3 S7 の形: 7.0、決めること 8、8 章。
- R4 s7-hang の同意と結果: 7.2、決めること 3、8 章。
- R5 Codex の見直し: 1.4、2.4、5 章のチェックポイント、8 章、9 章、決めること 11。
- R6 証拠とログ: 3 の 51、7.3、6.1(`nested_title_marker`)。
- R7 ロストと KMS、失敗、組み合わせ: 3 の 5、4.2、Z2、2.4 の戻り道。
- R8 OBS の設定とエンコーダ: 1.3、7.2 の s7-obs、ディスクの事前の検査。
- R9 notify-send とユーザーの通知のサービス: 1.3、3 の 32、4.5、決めること 9、8 章。
- R10 X5 と GNOME の helper、名前の取り直し: 3 の 14、3 の 17(`DO_NOT_QUEUE`)、2.2 の 3、8 章(低 → 中)。
- R11 D-Bus の面の呼び手: 3 の 46、P4、P6a、2.2 の 7。
- R12 キャプチャ中の印がない: 3 の 13、C4(+0.1 週)、決めること 5。
- R13 止める点の戻り道と抜け: 2.4、波 1b と 5、9 章の予備。
- R14 決めることの欠け: 決めること 7–11。
- R15 S7a の具体さ: 7.1。
- R16 S7 の長さと実行: 7.2(S7-1 と S7-2)、7.4(U5)、T1。
- R17 Wayfire を使う間の GPU の試験: 3 の 42、1.2 の注、5 章の表、8 章。
- R18 Z13 の残すもの: 3 の 4、2.4。

**採らなかったもの、変えて採ったもの**

- F10 の終了コード 3: 75(EX_TEMPFAIL)にした(A5。調査 A hot-reload F3 の推奨と同じで、ホストの 0–2 から離れる)。別案のホストからの `kokectl policy restart` は採らない。ホストが kokeWM のソケットを自分で探すことになり、3 の 32 の「ホストは場所を決めない」と合わないため。
- F1 の別案(Smithay の patch 5 で古い文脈のテクスチャを消す)と F8 の (b)(表の口を足す patch 5): 採らない。どちらもユーザーの承認が要り(ADR-002 決定 4)、自前の道で足りる。
- A2 の「スキーマから消さず reserved にする」: reserved は生成の型からフィールドを消し利用者のソースを壊すので、deprecated の印にした。SDK の型の切り離しは H1 に入れたが、削る順(2.4)に置いた。
- A6 の「GiveUp で組み込みの既定に戻す」のうちバインドの stand-in の扱い: 案だけ書き、ADR-022 で決める。今の ADR-018 の振る舞い(手での退避の間も stand-in が働く)を変えるため。
- R11 の Screenshot の書き先の許可(写真のディレクトリと `$XDG_RUNTIME_DIR`): xdp-gnome が渡す書き先を X5 で記録してから決める。決め打ちで xdp-gnome の書き先を断る恐れがあるため。
- S7 と S10 の見積りの数(M3-0 6.6–7.4 週、M3-0 34–52 時間、M3 80–124 時間): ほかの所見の増えと合わせて数え直した(9 章。M3-0 7.25–8.85 週、35–58 時間。M3 20–23.75 週、96–155 時間)。暦の割合と M3-0 の予備、閉じる作業の 1–3 日、暦の期限はそのまま採った。
- S17 の s7-suspend と R16 の「R3 は M4 のセッションへ」: S7-2 の任意の実行にし、時間が足りなければ M4 のセッションへ。
- R16 の「s7-reload を S7 から外す」: 採って任意の U5(ネスト)にし、A3 の「隔離の印と last-good が書かれた」の確認はそこで見る。
- F9 の「本物の mutter を起こす」と R10 の「標準のサービスのディレクトリで起こす」: Sandbox の中で、kokeWM のセッションの外、fingerprint を前後に、終わりにそのバスで起きたプロセスを止める、という条件をつけて採った。
- S4 の「Z13 → Z11 → Z1」: 採ったが、Z11 のうち追記の草案は波 0 に残した。
- S13 の「CP-M3-0 の観点に契約の handshake」: handshake の実装を M3 の Z7b に移した(S8)ので、観点は CP-M3-1b に置いた。
- R14 の 7 の見本の中身: 3 の 16 の暫定(wlr)と最後(gnome)を両方残すため、見本を 2 つのファイルに分けた。
- R12 の印の値(waybar 用): C4 に入れたが任意にし、削る順に置いた。
