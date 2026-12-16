# M2 を main に入れる前の Codex の見直し(記録)

- ステータス: 記録(2026-10-09、マージの準備ができた時点。波 3 のコミット(96b6baf)、マージの前の TTY のセッション、B9-UD1 の (a) の残り、そのセッションで Wayfire が壊れた件の原因の調べと `tty-run.sh` の直し A と C、マージの前の差分の見直し R3 とその直し、R3 の直しの見直し R4 の後と、2026-10-09 の ADR のステータスの確定とユーザーの決定(14 章の 5)の後。残りは、マージの前の文書のコミットと `git merge --ff-only m2`(ユーザーの承認)。波ごとに書き足す)。
- 計画: `target/m3-0/codex-review-plan.md`(git の外の草案。12 章の決めることは 2026-10-08 にユーザーがすべて推奨どおりに承認した)。この文書の 1–6 章は、その計画の要点を短く写したもの。
- 元の記録(どれも git の外。ここには要点と ID だけを書き、画面やログの私的なものは写さない):
  - Codex の答え `target/codex-review/B<n>.md`、経過と依頼の写し `B<n>.err`、回したコマンド `B<n>.sh`。
  - 仕分け `target/codex-review/B<n>-triage.md` と、機械が読む写し `B<n>-triage.json`。指摘ごとの理由、証拠、直し方、赤の試験はこちら。
  - 直しの作業者の差分と赤の記録 `target/codex-fix/`(波 1 は `w1*`、波 2 は `w2-*` と `w2b-*`、波 3 は `w3*`。作業者ごとのレビュー役の記録は `*-rv-logs/`)、門のログ `target/codex-fix/w1-*.log`、`w2-*.log`、`w3-*.log`。R は `target/codex-review/R.*`、R2 は `R2.*`、R3 は `R3.*`、R4 は `R4.*` と、R4 に見せた R3 の直しだけの差分 `R4-fix.diff`。R3 の赤と門のログは `target/premerge/r3-*.log`。
- 略: `core/` = `crates/kokewm-core/src/`。**束**(B1–B10)は Codex の 1 回の実行に出す範囲、**領域**(G1–G18)は大きさを数えるためのファイルの分け方。**R** は直しの波をまとめて Codex に見せる最後の 1 回。**UD** は仕分けの記録の「ユーザーに決めてほしいこと」で、束の名を付けて B3-UD1 のように呼ぶ。

## 0. 要約

- **範囲**: `main..m2`(7075968..9e9a2dc)の 37 コミット。M1a、M1b、M2 のうち Claude のレビューだけで入ったものの全部。
- **回した**: 2026-10-08 03:45–05:09 に、B1 から B10 を 1 回ずつ危険の順に。Codex の上限は同じ日に戻っていて(ユーザー)、計画が見込んだ 10-11 より早く回せた。上限には当たらず、どの束も続き(`B<n>b`)は要らない。
- **指摘**: Codex は 71 件(critical 21、major 31、minor 19)。仕分けの後は critical 6、major 9、minor 52、取り下げ 4。判定は、確か 65、推測のまま 1、取り下げ 4、重複 1。ほかに確かめ役の気づきが 1 件(B10-X1。確か、minor)。
- **直しの波 1**(2026-10-08。e1b4cb6 でコミットした): 23 件。
  - 確かな critical: B1-02(重なる upload の矩形)、B2-01(寸法を見る前の shm の写し)、B5-01(IPC の 1 接続による loop の占有)。
  - 確かな major: B1-01、B1-03、B1-04、B2-04、B3-07、B4-01、B10-02。
  - minor: B1-05、B1-06、B1-07(前半)、B1-08、B2-05、B3-10(type 1 の半分)、B3-11、B4-03、B4-04、B4-05、B5-02、B5-06(部分 1)、B10-08。
  - 門: `check.sh`、`check-cs.sh`、`check-gpu.sh`(GPU の試験 2278、e2e 296)が緑。`desktop-fingerprint.sh` は前後で同じ(9 章)。
  - B1-01 は統合のレビューで改めた: クライアントの dmabuf は書き手を呼び手が待つ import にし、フレームは GPU で待たない(pre-commit の待ちに任せる。不正なクライアントが 1 本のキューを止めないため。9.2)。
- **ユーザーの決定**(2026-10-08): 10 章の問いに、すべて推奨どおりに答えた。drm-ffi を写して patch を当てる(B3-01)、Smithay の patch 5 を今足す(B6-05)、B2-02 と B6-06 は M3-0 の Z1 で直す(B2-02 はマージの条件 2 の例外)、B3-03 は記録だけ、fail-closed(B2-03)と unlock でのキーの上げ(B4-02)を入れる、付随の命令の今の意味を ADR-018 に書いて形は Z7 で決める(B6-03 の残り、B9-01)、ほかは M3-0 と M3 へ回す。
- **直しの波 2**(2026-10-08。47ca2f8 でコミットした): 31 件(11 章)。
  - 確かな critical: B3-01(drm-ffi の `tmp_mode`。写しと patch)、B6-01(深い dialog の鎖の regroup)、B8-01(lock の上に描かれる cursor surface)。
  - 確かな major: B6-05(xdg の装飾の destroy。Smithay の patch 5)。
  - minor: B2-03、B3-02、B4-02、B5-05、B5-06(部分 2)、B5-07、B5-08、B5-09、B5-10、B6-02、B6-03(Rust の側)、B7-02、B7-03、B7-04、B7-05、B7-06、B8-02、B8-03、B9-02、B10-03、B10-04、B10-05、B10-07、B10-09、B10-11、B10-12、B10-X1。
  - 門: `check.sh`(試験 2695。写した drm-ffi の 25 を含む)、`check-cs.sh`、`check-gpu.sh`(GPU と core の試験 2348、e2e 305)が緑。`desktop-fingerprint.sh` は前後で同じ(11.3)。
- **R**(2026-10-08 14:37–14:42。12 章): 9e9a2dc..47ca2f8 を Codex に見せた。4 件(major 2、minor 2。critical なし)。R-01(B2-02。既知)は Z1 で直すまま。Codex は延期を「main が Z1 まで explicit sync のクライアントに使われない」間だけ受け入れられるとした(5 章の例外の条件に書いた)。R-02(B6-05 の近く。作り直した装飾に configure が届かない)と R-04(B2-03 の作れない側の試験)は直しの波 3 で直した。R-03(B10-05。同じセッションの中の PID の再利用)は M3-0 の Z12 に回した。取り下げと回したものは、Codex がどれも妥当とした。
- **直しの波 3**(2026-10-08。96b6baf でコミットした): R-02(Smithay の patch 5 を広げた)と R-04(試験だけの継ぎ目と試験)。門は 12.4。波 3 の差分を R2 で Codex に見せ、新しい指摘はなかった(12.5)。
- **残る確かな critical**: なし。推測のままの critical もない。
- **残る確かな major**: B2-02(= R-01)だけ。M3-0 の Z1 で直す(ユーザーの決定。マージの条件 2 の例外。5 章)。(2026-10-09: ブランチ `m3` の Z1 で直した。下の「M3-0 の Z1」)
- **回したもの**: M3-0 へ B3-05(Z16)、B3-06 と B7-01(Z2)、B3-09、B2-02、B6-06(Z1)、B9-01 と B6-03 の残り(Z7)、B10-06(Z12)。M3 へ B5-03、B5-04(H4)、B6-04(R4b)、B9-03(H1)、B10-10、B10-13(R2b)。R から Z12 へ R-03。記録だけは B1-07 の後半、B3-03、B3-04、B3-08、B3-10 の checksum の半分、B5-06 の部分 3、B9-04、B10-01。
- **マージの前**(14 章の 1–4。2026-10-08): 波 3 のコミット(96b6baf)、B9-UD1 の (a) の残り(SDK と failover の doc、固める試験)、マージの前の短い TTY のセッション(B3-01。6 章の 3)は済んだ。TTY のセッションで、s6-vt-auto の 1 回目の往復の間に Wayfire の側の atomic commit がすべて断られた。原因は分かり、kokeWM の回帰ではない: Wayfire の wlroots 0.20.2 が VT の pause をまたいで古い CRTC の割り当てを持ち越すこと(wlroots の 0.19 からの回帰。テキストの VT の fbcon が割り当てを変えていた)と、`tty-run.sh` がデスクトップの VT を取り違えて 10 回ともテキストの VT に渡したこと(14 章の 4)。`tty-run.sh` の直し A(デスクトップの VT の選び方)と C(`desktop.log` の行)も入れた(14 章の 4)。
- **R3**(2026-10-08 19:35–19:37。12.6): マージの前に stage した差分のコード(A と C とその試験、B9-UD1 の (a) の残り)を Codex に見せた。3 件(major 2、minor 1。critical なし)。どれも確かで、マージの前に赤の試験から直した: R3-01(同じ VT のユーザーの 2 つの Wayland のセッションを `find_desktop_vt` と事前の検査が通した)、R3-02(`desktop.log` の grep が行のどこでも部分一致し、私的な文に `types/output` などがあれば写した。行の形で選ぶようにした)、R3-03(SDK の `TakeCommands` の doc に手での退避の例外がなかった)。門は 12.6。
- **R4**(2026-10-08 19:48–19:50。12.7): R3 の直しの差分だけを Codex に見せた。R3-02 と R3-03 は閉じ、R3-01 は一部。新しい指摘は 1 件、R4-01(Codex は major。`find_desktop_vt` が `VTNr` のない生きた Wayland のセッションを数えないので、ユーザーの 2 つ目のセッションが VT を持たなければ、もう 1 つの VT を返す)。`desktop_log` のソースの欄での選び方に新しい指摘はない。R4-01 は直した(12.7。VT のないものも含めてユーザーの生きた Wayland のセッションを数え、ちょうど 1 つで VT があるときだけ VT を返す。事前の検査も、ほかの VT か VT のないユーザーの Wayland のセッションを「your other Wayland sessions」として挙げて FAIL にする。赤の試験 2 つ)。
- **R5**(2026-10-08 19:53–19:54。12.7): R4-01 の直しだけを見せ、指摘なし(R4-01 は閉じた。2 つの赤の試験は直す前に赤)。これで Codex の見直しは閉じた。
- **次**(14 章の 5): マージの準備ができた。ADR のステータスは 2026-10-09 にユーザーが承認し(「全部すすめで」)、照合でユーザーに回したもの(A1–A11)と設計書 v0.5 の注(D4)にも推奨どおりに答えた。決定は各 ADR の「追記: M2 の完了でのユーザーの決定(2026-10-09)」と 14 章の 5 に書き、M3-0 に回したもの(Z1 の新しい ADR、Z10 の REUSE.toml、Z17–Z19)は m3-plan に足した。残りは、マージの前の文書のコミットと `git merge --ff-only m2`(ユーザーの承認)。割り当ての門 B は M3-0 の Z12、kokeWM の側の経路の外し D は M3-0 でユーザーと決める。wlroots への報告はユーザーが決める。((2026-12-10)報告しない(基本的には): judgment-log 150 章の J-12538、J-12559)
- **M3-0 の Z1**(2026-10-09、ブランチ `m3`。m3-plan 5 章の Z1): Smithay を cf43a02 に上げ、B2-02(= R-01)を Smithay の patch 6(当てる前に置き換えた commit の release point を、前に表示していたバッファの解放まで持ち越す。R-01 の形)で、B6-06 を patch 7(`dnd_requested` に origin を渡し、origin が押した surface か、そこから subsurface の親をたどって当たる surface でなければ断る。mutter と同じ)で直した。赤の試験は `app::in_flight::tests::superseded` の 4 本と `app::dnd::tests::a_drag_from_another_window_of_the_presser_is_refused`。R-01 の条件(main を Z1 まで explicit sync のクライアントに使わない)は終わった(ADR-015 の追記 M3-0 の Z1 の 3)。Z1 の読み直し(B2-01、B3-03、B3-07、B5-06、B5-UD3)は ADR-002 の追記 M3-0 の Z1 の 4 と 6。B3-09 は drm-rs を取っていないので見ていない。

## 1. 範囲と大きさ

- 範囲は `main..m2` の 37 コミット(M1a 15、M1b 6、M2 16)。枝は一本で merge のコミットはない。製品のコードが変わるのは 1b4fe94 まで。後の 3 つ(3ad1df7、0fe821d、9e9a2dc)は文書、証拠、SPDX の 1 行、どの `mod` も宣言しないファイルの削除だけ。
- これまでのレビュー: M0(7075968)は Codex が見た。99bd88f(M1a の計画)の後は上限で Codex が使えず、すべて Claude のレビューだけで入った。M2 の波 8(bb9ee94)と波 9(8e15791)はレビューがなく、スナップ(1b4fe94)は軽いレビューだけ。
- 大きさ: 1,273 ファイル、+406,673 行。文書、証拠、Smithay の写し(patch と README を除く)、生成物、ライセンスの全文、試験の fixture を除くと 656 ファイル、+218,042 行(製品 106,678、試験 111,364)。
  - Smithay の写しは上流の 928d4a9 と同じなので見ない(写しと `kokewm.patch` の一致は `check.sh` が見る)。
  - 文書は見直しの対象にしないが、各束で前提として読ませ、ADR と実装の食い違いを指摘の種類に入れた(ADR-017–020 はマージのときに確定するため)。
- 18 の領域を 10 の束にまとめた(556 ファイル、179,731 行)。試験の基盤の残り(G18 の 100 ファイル、38,311 行)は束に入れず、各束の「試験の穴」の参照として名指した(行ごとの見直しではない。6 章の決定 6)。

## 2. 束(危険の順)

| 束 | 中身 | 領域 | ファイル | 行(+) | 製品 / 試験 | この順の理由 |
|---|---|---|---|---|---|---|
| B1 | GPU の芯(koke-gpu、koke-resource) | G1 | 66 | 18,041 | 8,411 / 9,630 | unsafe の大半、Vulkan の寿命、dmabuf と sync_file の fd。誤りは UB か GPU の hang で、ユーザーの Wayfire と同じ GPU |
| B2 | クライアントのバッファと同期、Smithay のアダプタと patch | G4、G5、G6 | 30 | 12,371 | 8,660 / 3,711 | クライアントのバッファが GPU に届く道、`copy_rows`、syncobj、上流を変える patch。どのクライアントからも突ける |
| B3 | TTY、KMS、色と HDR | G7 | 34 | 19,976 | 12,452 / 7,524 | 誤りはセッションを失う(画面、VT、DRM のマスター)。EDID はモニタからの値 |
| B4 | 入力、IME、lock、idle | G10 | 56 | 20,195 | 11,876 / 8,319 | lock の穴とキーの漏れ。自前の IM、TI、VK のプロトコル |
| B5 | プロセス、設定、IPC | G16 | 53 | 17,599 | 13,416 / 4,183 | 子への fd の漏れ、プロセスグループへの signal、同じ uid の IPC |
| B6 | シェルと窓の一生 | G11、G12 | 57 | 16,830 | 9,001 / 7,829 | どのクライアントも送れる要求での panic と固まり、特権の global、xdg-shell と DnD の適合 |
| B7 | 出力の構成、hotplug、復帰、フレームの時計 | G8、G9 | 59 | 20,748 | 11,607 / 9,141 | クライアントが永久に待つ筋、hotplug と起床の競合 |
| B8 | 描画(koke-render、koke-color、シーン) | G2、G3 | 63 | 18,280 | 9,588 / 8,692 | 誤りは主に画素とダメージ。ゴールデンと validation で多く覆われる |
| B9 | ポリシーの契約と C# | G13、G14 | 89 | 17,245 | 10,133 / 7,112 | 別のプロセスとの契約。契約 v2(Z7)の土台 |
| B10 | ネストのバックエンドと開発の道具 | G15、G17、G18 の 13 ファイル | 49 | 18,446 | 11,534 / 6,912 | 開発専用(ADR-013)。スクリプトと試験の隔離がユーザーのデスクトップを壊さないか |

## 3. 回し方

- コマンド(smart-friend-cdx の形): `codex exec --skip-git-repo-check --sandbox read-only --cd ~/git/kokeWM -m gpt-5.6-sol -c 'service_tier="fast"' "<依頼>" < /dev/null > target/codex-review/B<n>.md 2> target/codex-review/B<n>.err`。reasoning effort は Codex の既定(medium)。
- 依頼の文は 3 つでできる。束ごとの頭(対象、前に読むもの、参照、試験の穴の参照、特に見てほしい所)、共通の観点、共通の決まり。共通の部分はどの束でも同じ文にして、指摘を比べられるようにした。
  - 観点は 6 つ: 正しさ、安全(unsafe、GPU の寿命、fd の所有)、並行と再入、適合(Wayland、カーネルの uAPI、Vulkan)、試験の穴、ADR と出自。
  - 決まり: ビルド、試験、cargo、dotnet、`scripts/` の下、kokewm、kokectl を実行しない。/dev、D-Bus、Wayland のソケットに触らず読むだけ(ユーザーは同じ機械で Wayfire を使っている)。答えの形は、ID(`B<n>-NN`)、重さ(定義つき)、確かさ、場所、起きる筋道、直し方、赤になる試験の案、最後に読んだファイルと読まなかったファイル。
  - B1 の Codex は依頼にない smart-friend-cc を約 10 分併走させた(読むだけのコマンドだけで、実害はない)。B2 から「ほかのエージェントやモデルを起動しない」を足した。
- 1 回に 1 束、危険の順に。出す前に、本体の作業木がきれいで `m2` の 9e9a2dc にあることを見た(Codex は `--cd` の木を読む)。終わったら `.err` で上限の文を探し、session id と読まなかったファイルを記録に写した。
- Codex の実行は GPU もバスも使わないので、ユーザーが Wayfire を使っている間に回してよい。直しの統合と `check-*.sh` は Codex の実行と重ねない。

## 4. 仕分けの規則

- 束ごとに Claude の確かめ役 1 人(直す人とは別)が、指摘ごとに HEAD のコードと仕様で筋道をたどった。ビルドと試験は回していない(赤は直しの作業者が worktree で見る)。
  - **確か**: 直す前に赤になる試験を書けた、または ファイル:行 と仕様で筋道が閉じた。
  - **推測のまま**: 筋道が閉じず、試験も書けない。
  - **取り下げ**: コードか仕様が指摘と違うことを示せた。理由を残し、R で Codex に見せる。
  - **重複**: 別の束の指摘と同じ。先の ID に寄せる。
- 重さは Codex の値を確かめ役が見直す。critical = 未定義動作、データの破壊、セッションが落ちるか固まる、lock や特権の穴。major = 普通の使い方で起きる誤り、資源の漏れ、プロトコルの違反。minor = その他。
  - B1 は GPU の指摘のためにこれを細かくした: critical = 今の kokeWM から普通に届く VU の違反か、上限のない確保。major = safe な公開 API からだけ届く VU の違反か、不正なクライアントだけが届くもの。minor = VU の違反がなく、契約や文書との食い違いだけ。
- 振り分け:

| 判定と重さ | 扱い |
|---|---|
| 確か、critical / major | マージの前に直す(直しの波) |
| 確か、minor | 小さければ(1 ファイルの中、半日未満)直しの波で直す。そうでなければ記録して M3-0 か M3 の項目に回す |
| 推測のまま、critical | 2 人目の確かめ役、それでも決まらなければ R で Codex に問う。決まるまでマージしない |
| 推測のまま、major / minor | 記録して回す |
| ADR の決定やユーザーの決定に触れる(Smithay に patch を足す、依存を足す、ネットの取得など) | 直さずユーザーに聞く。決定を変えるなら新しい ADR、範囲を広げるだけなら追記 |
| 文書の食い違い | コードが正しければ文書を、ADR が正しければコードを直す |
| 書式、名前、設計の提案 | 記録だけ。リファクタリングのセッションに回す |

- **M3-0 で作り直す所に当たる指摘**(Z1 Smithay の上げ、Z2 デバイスロスト、Z3 パスの時刻、Z4 shm の上げ): M2 の振る舞いとして害があるもの(落ちる、漏れる、安全の穴)はマージの前に直す。作り直しで消えるものは、その項目の試験の条件に ID を添えて回す(m3-plan 5 章)。
- **止める点**: 確かな critical の出た束は、その直しを最初の波にする。直しの見積りが暦で 3 日を超えそうならユーザーに知らせる(B4 の仕分けの時点で超える見込みになった。10 章の「知らせること」)。

## 5. 直しの波、門、R、マージ

- **置き場**: 直しは `m2` に入れる(`m1a-vulkan` と `m1b` は `m2` の祖先で、`main` には `m2` を 1 回で入れる)。
- **波**: 2–3 束ごとに 1 波。作業者は 2–3 人までで、ファイルが重ならないように分ける。
- **作業者の決まり**: 作業者ごとに worktree と自分の `CARGO_TARGET_DIR`(worktree の間で共有しない)。ビルドと試験は `flock target/locks/build.lock scripts/capped.sh` の下で。`/tmp` に書かない。変異は写しでだけ。試験を先に書いて赤を見る。作業者は署名のコミットをしない(stage して渡す)。ディスクの空きが 60 GB を切ったら新しい作業者を始めず、40 GB を切ったらビルドと試験を止めて整理する。
- **統合と門**(本体の作業木で、Codex の実行と重ねない):
  1. `scripts/check.sh`。
  2. C#、`proto`、C# のホストを使う e2e に触れたら `scripts/check-cs.sh`(`check-gpu.sh` より先)。
  3. `scripts/check-gpu.sh`。ユーザーの Wayfire と同じ A770 で走る。回す前には知らせない(6 章の 7)。`target/locks/no-gpu` があれば回さない。前後に `scripts/desktop-fingerprint.sh` を回し、差が出たらその場で止めてユーザーに知らせる。
  4. 文書: この記録、`docs/architecture.md`、当たる ADR の日付つきの追記、`docs/design/m2-plan.md` の 15.14、`docs/design/m3-plan.md` の回した項目。
  5. 軽いレビュー(Claude 1 人で、その波の観点を回す)。
  6. コミット: 直前にユーザーに gpg-agent を準備してもらい、返事の直後に `m2` に。題は `M2 Codex fixes wave N: ...`。コミットの後に片付けを `;` でつながない。
- **TTY の回帰**: 直しがセッションの始めと終わり、VT、KMS の commit、libinput に触る critical なら、マージの前に短い TTY のセッション(10–15 分)。そうでなければ M3-0 の後の S7a に入れる(6 章の 3)。計測した道に届く直しは、当たる計測をユーザーの許可を得て回す。
- **R**: 全部の直しの波の後に 1 回、範囲は 9e9a2dc..(直しの最後のコミット)。直しが筋道を本当に閉じるか、新しい誤りを入れていないか、赤の試験が本当にその筋道を試すか、取り下げと回した扱いが妥当かを問う。R の指摘も 4 章で仕分け、確かな critical / major が出たらもう 1 波直してその差分だけをもう一度見せる。
- **マージの条件**: (1) B1–B10 が済んだ、または残りをユーザーが受け入れた。(2) 確かな critical と major がすべて直った。推測のままの critical がない。(3) R が済み、仕分けた。(4) `m2` の HEAD で門(1–3)が緑。(5) この記録をコミットした。
  - 条件 2 の例外(ユーザーの決定、2026-10-08。B2-UD1 の (b)): B2-02(確かな major。同期 subsurface の当てていない commit を置き換えると、前の release point をすぐ signal する)は M2 で直さず、M3-0 の Z1(Smithay の上げ)で直す。赤の試験を Z1 の条件にする(m3-plan 5 章)。ほかの確かな critical と major は、波 1 と波 2 ですべて直した(R の major の R-02 は波 3 で)。
  - R の Codex の判断(R-01。12 章): この延期は、main が Z1 まで explicit sync(linux-drm-syncobj-v1)のクライアントに使われない間だけ受け入れられる。技術の上では条件 2 を満たさず、運用の上の例外である。Z1 はマージの後の最初のコミット(m3-plan の波 1)なので、窓はマージから Z1 まで。この条件はマージのときにユーザーに見せる(14 章)。(2026-10-09: Z1 で直し、条件は終わった。0 章の「M3-0 の Z1」)
- **マージのとき**: ADR-017–020 と M2 の追記のステータスを確定する。後に回した M1a / M1b の ADR の照合と承認も一緒にする(6 章の 5)。(2026-10-09: 確定した。14 章の 5)形は `git merge --ff-only m2`。remote はないので push しない。古い枝は消さない。
- **詰まったとき**(m3-plan の決めること 11 の (a)): 10-13 までに終わらないか上限に当たったら、`m2` の HEAD から `m3` を切って M3-0 の波 1 を始める。見直しと直しは `m2` で続け、直しの波のたびに `m3` に `m2` を merge する。`main` には見直しの済んだ `m2` を先に入れる。

## 6. ユーザーの決定(2026-10-08)

計画の 12 章への答えは「全部おすすめで」。7 はチャットで示した形にした。

1. 直しはすべて `m2` で行う(M1a の分を `m1a-vulkan` で直して merge する形はとらない)。
2. 波ごとは Claude の軽いレビューで `m2` にコミットし、Codex は最後の R でまとめて見る。
3. TTY に届く直しの回帰: セッションの始めと終わり、VT、KMS の commit、libinput に触る critical の直しがあればマージの前に短い TTY のセッション、なければ S7a に入れる。
4. マージは `git merge --ff-only m2`。
5. マージのときに、ADR-017–020 と M2 の追記に加えて、後に回した M1a / M1b の ADR の照合と承認もする。
6. 試験の基盤の残り(100 ファイル)は Codex に行ごとに出さず、各束の「試験の穴」の参照だけにする。
7. GPU の門は回す前に知らせない。ユーザーが止めたいときは `touch ~/git/kokeWM/target/locks/no-gpu` で止め、作業者は回す前にこのファイルを見る。

あわせて: Codex の上限は同じ日に戻った(ユーザー)。lock の間も緊急の組 5 つがすべて効くことは、ユーザーが今のままとした(ADR-017 決定 6 の注)。

## 7. 束の記録

どの束も HEAD は 9e9a2dc、終了コード 0、`.err` に上限の文はない(B1 の `.err` の「usage limit」の 2 行は、併走した smart-friend-cc が読んだ文の引用で、上限ではない)。重さは critical / major / minor。(2026-12-16 の注: 公開のため、Codex の session id を消した。この表の欄は「—」にし、12 章の R、R3、R4 の文からは id を除いた)

| 束 | 時刻 | Codex の session id | tokens | Codex の重さ | 仕分けの後 | 判定(確か / 推測 / 取り下げ / 重複) | 続き |
|---|---|---|---|---|---|---|---|
| B1 | 03:45–03:57 | — | 353,666 | 5 / 2 / 1 | 1 / 3 / 4 | 8 / 0 / 0 / 0(B1-07 の後半は取り下げ) | 要らない |
| B2 | 03:58–04:05 | — | 460,877 | 1 / 3 / 1 | 1 / 2 / 2 | 5 / 0 / 0 / 0 | 要らない |
| B3 | 04:05–04:20 | — | 648,060 | 3 / 5 / 3 | 1 / 1 / 7、取り下げ 2 | 8 / 1 / 2 / 0 | 要らない |
| B4 | 04:20–04:28 | — | 372,279 | 2 / 2 / 1 | 0 / 1 / 4 | 5 / 0 / 0 / 0 | 要らない |
| B5 | 04:28–04:36 | — | 415,893 | 2 / 5 / 3 | 1 / 0 / 9 | 10 / 0 / 0 / 0 | 要らない |
| B6 | 04:36–04:44 | — | 436,298 | 1 / 5 / 0 | 1 / 1 / 4 | 6 / 0 / 0 / 0 | 要らない |
| B7 | 04:44–04:51 | — | 453,324 | 1 / 1 / 4 | 0 / 0 / 6 | 5 / 0 / 0 / 1 | 要らない |
| B8 | 04:51–05:00 | — | 454,438 | 1 / 1 / 1 | 1 / 0 / 2 | 3 / 0 / 0 / 0 | 要らない |
| B9 | 05:00–05:04 | — | 288,179 | 0 / 2 / 2 | 0 / 0 / 3、取り下げ 1 | 3 / 0 / 1 / 0 | 要らない |
| B10 | 05:04–05:09 | — | 315,098 | 5 / 5 / 3 | 0 / 1 / 11、取り下げ 1 | 12 / 0 / 1 / 0 | 要らない |
| 計 | 03:45–05:09 | — | 4,198,112 | 21 / 31 / 19 | 6 / 9 / 52、取り下げ 4 | 65 / 1 / 4 / 1 | — |

- 時刻は 2026-10-08(JST)。仕分けは同じ日の 04:19–05:39 に束ごとに書いた。
- B7 の minor 6 には、B3-06 に寄せた重複の B7-01 を数えた。B10 の行に B10-X1(確かめ役の気づき)は数えていない。

## 8. 指摘の一覧

重さは「Codex → 仕分けの後」。R の指摘(R-01..R-04)は 12.2 の表。状態は次のどれか: **波 1 で直した** / **波 2 で直した** / **Z1 で直す**(M3-0 の Smithay の上げで。B2-02 はマージの条件 2 の例外) / **M3-0 の項目** / **M3 の項目** / **記録だけ**。10 章の問いはすべて答えが出たので、決定待ちはない。赤の試験の名と直し方の詳細は 9 章(波 1)、11 章(波 2)と各束の仕分けの記録。

| ID | 要点 | 重さ | 判定 | 扱い | 状態 |
|---|---|---|---|---|---|
| B1-01 | `Submission::render` が、Sampled で import した外部の入力の書き手(implicit fence)を待たない | critical → major | 確か | 描く前に入力の `EXPORT_SYNC_FILE(READ)` を待つ。書き手を呼び手が待つ import(kokeWM のクライアントの dmabuf)は待たない(統合のレビューで改めた。9.2) | 波 1 で直した |
| B1-02 | 重なる upload の矩形が 1 回の `vkCmdCopyBufferToImage` の複数の region になる(VUID-…-pRegions-12483)。staging は面積の和で上限がない | critical → critical | 確か | koke-gpu が重なりを断り、koke-render が damage を互いに素な矩形にする | 波 1 で直した |
| B1-03 | push ブロックの row-major の行列の大きさを `stride × 列` と小さく数える | critical → major | 確か | row-major を数える | 波 1 で直した |
| B1-04 | VS→FS の照合が Component と、interface block のメンバーの Location / Component を見ない | critical → major | 確か | Location と Component で照合し、メンバーの置き場を断る | 波 1 で直した |
| B1-05 | `CompletionSource for GpuDevice` が、ロスト以外の timeline の読みの失敗も「全部完了」にする | critical → minor | 確か | ほかの失敗は前に読んだ点。Z2 の条件にも | 波 1 で直した |
| B1-06 | フラグメントの出力の Index を見ない(Component の半分は spirv-val が断るので穴でない) | major → minor | 確か(Index の半分) | Index 0 を求める | 波 1 で直した |
| B1-07 | 前半: `take_slot` が timeline の読みの失敗を捨て、ロストの後も Busy か Ok を返す。後半: reset の失敗が旗を立てない | major → minor | 前半は確か。後半は取り下げ(`vkResetCommandBuffer` は DEVICE_LOST を返さない) | 前半を直す。Z2 の条件にも | 前半は波 1 で直した。後半は記録だけ |
| B1-08 | `SyncFile::wait` が EINTR のたびに最初の timeout で待ち直す | minor → minor | 確か | 残りの時間で待ち直す | 波 1 で直した |
| B2-01 | 寸法を見る前に shm のプールを丸ごと写す(最大 2 GiB)。断られた import を毎フレームやり直し、確保の失敗で abort する | critical → critical | 確か | プールを読む前に寸法と予算を見る。確保の失敗を誤りに。Z4 の条件にも | 波 1 で直した |
| B2-02 | 同期 subsurface のまだ当てていない commit を置き換えると、前の release point をすぐ signal し、表示中のバッファの点まで済みになる | major → major | 確か | Smithay の patch(置き換えた点をバッファの解放まで持ち越す)。ユーザーの決定(B2-UD1 の (b)): M2 では直さず Z1 で直す。赤の試験を Z1 の条件に | Z1 で直す(マージの条件 2 の例外。R-01: main が Z1 まで explicit sync のクライアントに使われない間だけ。5 章)。**Z1 で直した**(2026-10-09、`m3`。Smithay の patch 6。R-01 の条件は終わった) |
| B2-03 | fence の待ちを作れないか登録できないとき、待たずに commit を当てる(fail-open) | major → minor | 確か | fail-closed: 待ちを作れないか登録できない commit は当てず、クライアントを切る。implicit も acquire point も(B2-UD2 の (a)) | 波 2 で直した。作れない側の試験は R-04 で足した(波 3) |
| B2-04 | 同期 subsurface の commit を数えないので、待ち(fd、eventfd、kernel の登録)が上限なく増える | major → major | 確か | クライアント全体の上限に数える | 波 1 で直した |
| B2-05 | `mem_row_bytes` の u32 の掛け算があふれる(session のビルドで panic) | minor → minor | 確か | Result にする | 波 1 で直した |
| B3-01 | drm-ffi 0.9.1 の `get_connector` が、不変の束縛 `tmp_mode` をカーネルの書き込み先にする(見える mode がちょうど 1 つのとき。言語の UB) | critical → critical | 確か(Vec の半分は UB でない) | drm-ffi 0.9.1 を `third_party/drm-ffi` に写して patch を当てる(B3-UD1 の (a)。依存の版は変えない) | 波 2 で直した |
| B3-02 | drm-ffi の `get_properties` が、2 回の ioctl の間に property が増えると `set_len > capacity` になる | critical → minor | 確か | 同じ drm-ffi の patch で、2 回の ioctl の包み 10 個を直す。kokewm-core の局所の緩和(波 1 の作業者の案)は当てていない | 波 2 で直した |
| B3-03 | Smithay の libseat の `dispatch(0).unwrap()` と `disable().unwrap()` が seatd の失敗で panic する | critical → minor | 確か | seatd の構成(ADR-016 の logind の構成の外)の既知の制限として記録する(B3-UD2 の (b))。Z1 で upstream を見直す | 記録だけ(Z1 で見直す) |
| B3-04 | Smithay が disable の確認応答を返してから PauseSession を渡す | major → — | 取り下げ(logind では応答は libseat の中、provider が先に revoke、fd は unprivileged) | Z1 の条件に「主ノードの master の WARN は 1 回残る」 | 記録だけ |
| B3-05 | pause 中の終了で、`KmsDevice::drop` が paused の fd に DESTROYPROPBLOB を出す | major → minor | 確か | 直しは 7 ファイルと ADR-008 決定 11 の追記。M3-0 の新しい小項目 Z16 にする(B3-UD4。S7a の前) | M3-0 の項目(Z16) |
| B3-06 | 起床で捨てたフリップの遅れた事象が、捨てた時刻より後の印なら次のフレームを片付ける | major → minor | 確か | `queued_at` の規則で照らす | M3-0 の項目(Z2) |
| B3-07 | 同じポートで別のモニタに替わっても probe しないので、前のモニタの mode の一覧で modeset する | major → major | 確か | 別のモニタを見せるコネクタだけを probe する | 波 1 で直した |
| B3-08 | blob の destroy が失敗すると `HeldBlob` を忘れ、台帳からも消える | major → — | 取り下げ(DESTROYPROPBLOB は自分の blob に EIO を返さない) | — | 記録だけ |
| B3-09 | drm-ffi の GETCONNECTOR の安定化の loop に上限がない | minor → minor | 推測のまま | Z1 で upstream を見る。drm-ffi の patch にも入れない(B3-UD1 の 3) | M3-0 の項目(Z1) |
| B3-10 | HDR static metadata block の SM_0(type 1)を見ずに type 1 のメタデータを送る。EDID の checksum の半分 | minor → minor | type 1 の半分は確か。checksum の半分は取り下げ(カーネルが見る) | type 1 を述べる block だけを HDR のシンクにする | type 1 の半分は波 1 で直した。checksum の半分は記録だけ |
| B3-11 | EDID が述べた frame average を peak で切らず、MaxFALL > MaxCLL の blob を作る | minor → minor | 確か | frame average と min を peak で切る | 波 1 で直した |
| B4-01 | ポリシーの binding の答えを待つ保留の列が lock と unlock の境をまたぎ、lock 中の入力が desktop へ、lock の前の入力が lock へ行く | critical → major | 確か | lock と unlock の前に保留を流す | 波 1 で直した |
| B4-02 | lock の surface でキーを押したまま unlock すると、desktop の `wl_keyboard.enter` の keys に載る | critical → minor | 確か | unlock の前に、seat が押しているキーを lock の上で上げる。desktop の enter の keys は空(B4-UD1 の (a)) | 波 2 で直した |
| B4-03 | input-method-v2 の commit が、送った `done` の数より先の serial を受ける | major → minor | 確か | 受ける窓に上の端を足す | 波 1 で直した |
| B4-04 | libinput のボタンを seat の数で 1 つにしない(2 つの装置の同じボタンで press が 2 回、早い release) | major → minor | 確か | seat の数で訳す | 波 1 で直した |
| B4-05 | `KeyboardReset` が合成の押下の集合を見るので、VK が押しているキーを seat の持ち物にしない | minor → minor | 確か | held を seat の press として流す | 波 1 で直した |
| B5-01 | IPC の 1 つの接続が、読みと答えを上限なく回して event loop を占有できる | critical → critical | 確か | 1 回の起床の予算 | 波 1 で直した |
| B5-02 | IPC ソケットへのブロックする connect が、kokeWM の起動と kokectl を期限なく止めうる | critical → minor | 確か(1 バイトずつ返す相手の筋道は取り下げ) | 非ブロックの probe。kokectl に全体の期限 | 波 1 で直した(kokectl の終了コード 3 の遅い試験は波 2 で入れた) |
| B5-03 | 終了で SIGTERM だけを送り、SIGKILL も刈り取りもしない | major → minor | 確か | ADR-020 決定 1 に触れる。M3 の H4 に回す(B5-UD1)。group を終わらせる範囲は決めた(ADR-020 の追記) | M3 の項目(H4) |
| B5-04 | leader の終わりだけで process group を忘れ、残った子孫のまま次を起こす | major → minor | 確か | ADR-020 決定 1 に触れる。M3 の H4 に回す(B5-UD2) | M3 の項目(H4) |
| B5-05 | pidfd か源の登録に失敗した子を SIGTERM だけで手放し、刈らない | major → minor | 確か | すぐ SIGKILL、SIGCHLD で刈る | 波 2 で直した |
| B5-06 | IPC ソケットの引き継ぎと Drop が、パスの持ち主(inode)を確かめない | major → minor | 確か | 部分 1: inode を見て消す。部分 2: 終了で IPC を Wayland の flock の内で閉じる。部分 3: 隣のロックのファイル | 部分 1 は波 1、部分 2 は波 2 で直した。部分 3 は記録だけ |
| B5-07 | 子に渡す fd を許可の集合に絞らない(継いだ CLOEXEC なしの fd が子に渡る) | major → minor | 確か(Codex は推測) | `/proc/self/fd` を列挙して `add_close` | 波 2 で直した |
| B5-08 | 刈った起動の SIGKILL のタイマが残る | minor → minor | 確か | 刈ったらタイマを外す | 波 2 で直した |
| B5-09 | 設定のディレクトリごと置き換えると、自動の再読込が黙って止まる | minor → minor | 確か | 親も名前で見る | 波 2 で直した |
| B5-10 | X のロックとソケットの引き継ぎで、判定から unlink までに置き換わったファイルを消しうる | minor → minor | 確か | 判定したファイルを inode で消す | 波 2 で直した |
| B6-01 | 深い dialog の鎖で重なりの regroup が Θ(n²)。特権のないクライアント 1 つでセッションを固められる | critical → critical | 確か | 明示のスタックで回す | 波 2 で直した |
| B6-02 | 親が unmap か destroy しても、dialog を祖父へ付け替えない | major → minor | 確か | app の層で付け替える | 波 2 で直した |
| B6-03 | activation の答えを待つ間に始まった打鍵を、答えの後に見直さない | major → minor | 確か | Rust の門を直す。C# の `Workspaces` が Allow の前に送る命令(付随の命令)の今の意味は ADR-018 の追記に書き、形は Z7 で決める(B6-UD3、B9-UD1 の (a)) | Rust は波 2 で直した。残りは M3-0 の項目(Z7) |
| B6-04 | `xdg_popup.grab` の serial を確かめない | major → minor | 確か | クライアントごとの押下の serial の台帳(6 ファイル)。M3 の R4b(B6-UD4) | M3 の項目(R4b) |
| B6-05 | `zxdg_toplevel_decoration_v1` を destroy しても SSD が残る | major → major | 確か | Smithay の patch 5(既定で何もしない `decoration_destroyed` のフック 1 つ)。破棄の次の commit で外す(B6-UD1 の (a) と (i)) | 波 2 で直した。作り直した装飾の configure は R-02 で patch 5 を広げて直した(波 3) |
| B6-06 | `start_drag` の origin を Smithay が捨てる | major → minor | 確か | Smithay の patch。Z1 で直す(B6-UD2。ユーザーの決定) | Z1 で直す。**Z1 で直した**(2026-10-09、`m3`。Smithay の patch 7) |
| B7-01 | 起床で捨てたフリップの遅れた事象が realtime の印か印なしだと、比べずに次のフレームを済ませる | critical → minor | 重複(B3-06) | Z2 で B3-06 と一緒に | M3-0 の項目(Z2) |
| B7-02 | 実行中の変更と電源のキーがコネクタを含む識別の完全一致で、別のコネクタへの挿し替えで消える | major → minor | 確か | シリアルのあるモニタはコネクタを外して比べ、実行中の変更と電源がついて行く。残る振る舞いは記録(B7-UD1 の (b)) | 波 2 で直した |
| B7-03 | フリップを待つ間の DPMS off で、KMS の clear が断られても Off のまま | minor → minor | 確か | 断られたら前のまま(ADR-019 決定 2) | 波 2 で直した |
| B7-04 | `write_first` が最終のパスに直接書き、途中の失敗で壊れたファイルが残る | minor → minor | 確か | 一時のファイルと hard link | 波 2 で直した |
| B7-05 | `--save` が先のない symlink をリンクごと普通のファイルに置き換える | minor → minor | 確か | 先のない dangling なリンクは断る | 波 2 で直した |
| B7-06 | 帯域と PLL の拒否の偽物が mode とほかの CRTC を見ず、`roll_back` の 2 つの枝がどの試験でも通らない | minor → minor | 確か | 偽物を直して試験を足す | 波 2 で直した |
| B8-01 | lock の前に普通のクライアントが置いた cursor surface が、lock の cover と lock surface の上に描かれ続ける(drag icon の半分は取り下げ) | critical → critical | 確か | lock の間はそのクライアントの cursor を描かない | 波 2 で直した |
| B8-02 | `compile-shaders.sh` が、検査の前にコミットした SPIR-V を上書きする | major → minor | 確か | 検査してから置く | 波 2 で直した |
| B8-03 | 有限で大きすぎる reference white で、PQ の push の scale が f32 の +inf になる | minor → minor | 確か | 実行時の検査 | 波 2 で直した |
| B9-01 | 期限を過ぎた答えの前にホストが送った付随の命令は当たり、答えだけが FloatingPolicy の答えに替わる | major → minor | 確か | 今の意味(付随の命令はホスト自身の命令として当たる)を ADR-018 決定 3 の追記に書く。v2 の形は Z7(B9-UD1 の (a)) | M3-0 の項目(Z7)。今の意味は ADR-018 の追記(波 2) |
| B9-02 | 期限内に種類の違う Reply が来ると、pending を消費して代わりの答えを捨てる | major → minor | 確か(一部の筋道は取り下げ) | 種類違いは代わりの答えにする | 波 2 で直した |
| B9-03 | C# の既定のホストが、`KOKE_POLICY_FD` を消して FD_CLOEXEC を付ける前にポリシーを作る | minor → minor | 確か | H1 の xunit の条件 | M3 の項目(H1) |
| B9-04 | Rust の conformance の reader が、文字列の double(NaN など)を読めない | minor → — | 取り下げ | — | 記録だけ |
| B10-01 | submit の後の失敗(FenceExport、FenceAttach)で描画先の BO の lease がすぐ戻り、次のフレームが GPU の書き込みの前に書く | critical → — | 取り下げ(GPU-3 の own_wait が同じ BO の次の書き込みを順に並べる) | Z2 の条件に 1 行 | 記録だけ |
| B10-02 | `policy_host_publish` が DIR の空でないことだけを見て `rm -rf` する | critical → major | 確か(`/`、`.`、`..` は rm が断る) | `target/` の下だけを受ける | 波 1 で直した |
| B10-03 | `stop_suspends` と `stop_sudo_keepalive` が subshell の PID だけに TERM を送り、待っている子が残る | critical → minor | 確か | 待っている子も終わらせる | 波 2 で直した |
| B10-04 | ホストへの起動時の Wayland の roundtrip に期限がない | critical → minor | 確か | 5 秒の期限 | 波 2 で直した |
| B10-05 | 後片付けがログの古い PID を PGID とみなし、PID の再利用の後に無関係な group を殺しうる | critical → minor | 確か | スクリプトのセッションの中の group だけ | 波 2 で直した。同じセッションの中の PID の再利用は R-03 で M3-0 の Z12 へ |
| B10-06 | 品質の門が本物の HOME と XDG_RUNTIME_DIR を残す | major → minor | 確か(今届く道はない) | 門の環境は Z12 で(HOME は移さない。B10-UD3)。文書の言い過ぎだけ波 1 で直した | M3-0 の項目(Z12) |
| B10-07 | `u4-session.sh` がマネージャの読みの失敗と「変数が 0 個」を区別しない | major → minor | 確か | 読みの失敗を記録する | 波 2 で直した |
| B10-08 | `desktop-fingerprint.sh` がバスかマネージャを読めないと unknown を値として 0 で終わる | major → minor | 確か | 読めない事実として 2 で終わる | 波 1 で直した |
| B10-09 | ホストが送る dmabuf feedback の format_table の size を上限なしに Vec に取る | major → minor | 確か | 届く 1 MiB で読みを打ち切る | 波 2 で直した |
| B10-10 | 普通のバッファの create_immed への `failed` を無視する | major → minor | 確か | params を生かして failed を拾う。M3 の R2b(B10-UD1) | M3 の項目(R2b) |
| B10-11 | `Sandbox::contains` が字句の `starts_with` だけで symlink を見ない | minor → minor | 確か | 成分ごとに歩く | 波 2 で直した |
| B10-12 | `check-forbidden.sh` がシェバンのない `.service`、`.desktop`、`.xml` などを見ない | minor → minor | 確か | 許可リストに足す | 波 2 で直した |
| B10-13 | 起動の後の wl_seat と shortcuts-inhibit の manager の消失に追従しない。inhibitor の inactive はログだけ | minor → minor | 確か(seat の消失の側だけ) | 消失の側は R2b(B10-UD1)。inhibitor の反映と付け直しは変えない(B10-UD2。ADR-013 の決定のまま) | M3 の項目(R2b)。ADR に触れる部分は記録だけ |
| B10-X1 | (確かめ役の気づき。B5 の範囲)`parse_environment` が systemd の値だけの引用(`KEY=$'value'`)を読めず、戻しで文字どおりの `$'…'` をユーザーのマネージャに書く | — → minor | 確か | 値の引用を解く(`parse_environment`)。`u4-session.sh` の戻しのコマンドも systemd の引用のまま渡す | 波 2 で直した |

- Codex の注(指摘でないもの)の扱いは各束の記録の 8 章。M3-0 に足したもの(B1 と B2 と B3 の Z2 への注、B5 の GPU-lost の門)は m3-plan 5 章。記録だけのもの: ADR の方針への異論はない、GPL の出自の問題は見つからない、`check-deps.sh` の `spike_gate.rs` の丸ごとの例外は狭める方がはっきりする(設計の提案。リファクタリングへ)、text-input-v3 の enabled を leave をまたいで残すのは ADR-017 決定 11 の意図した外れ(マージで決定 11 に明記するかを照らす)。

## 9. 直しの波 1(2026-10-08)

### 9.1 組み方

7 つの単位を worktree(`target/wt-*`。どれも 9e9a2dc から)で並べ、3 回に分けて本体に統合した。単位の間でコードのファイルは重ならない。作業者の差分と赤のログは `target/codex-fix/`。

| 単位(worktree) | 指摘 |
|---|---|
| `wt-gpu-upload` | B1-01、B1-02、B1-05、B1-07(前半)、B1-08、B2-01、B2-05 |
| `wt-spirv-iface` | B1-03、B1-04、B1-06 |
| `wt-client-fences` | B2-04 |
| `wt-input` | B4-01、B4-03、B4-04、B4-05 |
| `wt-ipc` | B5-01、B5-02(kokeWM と kokectl)、B5-06(部分 1) |
| `wt-tty` | B3-07、B3-10(type 1 の半分)、B3-11 |
| `wt-scripts` | B10-02、B10-08 |

ユーザーの答えを待つ指摘の直しの案(B2-03、B3-02 の局所の緩和、B4-02)と、kokectl の任意の遅い試験(B5-02 の終了コード 3)は、作業者が `target/codex-fix/` に別の差分として置いた。波 1 では統合していない(波 2 で、ユーザーの決定の後に B2-03 と B4-02 の案を当て直し、kokectl の試験も入れた。B3-02 の局所の緩和は drm-ffi の patch に替えたので当てていない。11 章)。

### 9.2 直したこと

- **B1-02**: koke-gpu の `stage_upload`(`stage_upload_rows`、`Submission::upload` も)は、空でない矩形の組が重なれば `ContractError::OverlappingRegions` で断る(辺で接するだけなら通す)。koke-render の `PendingUploads::stage` は、先に damage を互いに素な矩形にする(`upload_rects`: 各矩形から先の矩形を引いた片。片が 16(`MAX_UPLOAD_RECTS`)を超えたら damage の外接矩形 1 つ)。staging は damage の union の面積になり、増幅も消えた。外接矩形は damage の行の中にあるので、`update_texture` の bytes はその行の画素を持つ約束にした。
  - 赤の試験: `overlapping_upload_rectangles_are_refused`(koke-gpu の GPU)、`update_texture_with_overlapping_damage_stages_each_texel_once`(koke-render の GPU)、`upload_rects_are_pairwise_disjoint_cover_the_damage_and_are_bounded` と `upload_rects_of_hostile_damage_are_bounded`(純粋)。
- **B1-01**: `Submission::render` は、外部の入力ごとに書き手の implicit fence(`EXPORT_SYNC_FILE(READ)`)を、外部の描画先には読み手と書き手の fence を、記録の前に待つ(未完了のときだけ wait semaphore に。同じ BO とアクセスは 1 回)。export の失敗はフレームの失敗(`GpuError::Sync`)。試験: `foreign_input_waits_for_pending_writer_once`。
  - **統合のレビューでの改め**: 上の形では、すべてのフレームがクライアントの dmabuf の書き手を GPU で待った。kokeWM はもう pre-commit の blocker(ADR-015 決定 9 と追記 M2 の 2)でバッファの準備まで commit を止めるので、行儀のよいクライアントにはこの待ちは要らない。commit の後も書き手の fence を残す不正なクライアントには害になる。キューは 1 本なので、すべての出力のフレームがその作業の後ろに並び、TTY でフリップが 12 秒を超えるとセッションは PresentFailed で終わる。B1-01 の前は、そのクライアントが自分の画素を崩すだけだった。
  - 改めた形(案 (a)): koke-gpu に `GpuDevice::import_awaited_dmabuf`(Sampled だけ。`ForeignImage::writers_awaited`)を足した。呼び手が書き手を、sample する submit の前に毎回待つと述べる import で、`render` はその入力の書き手を待たない。既定の `import_dmabuf` の入力と、外部の描画先、`copy_to_host` の元(印があっても)は待つ。印は safe(待っていない書き手で読むのは書きかけの画素で、未定義動作ではない。GPU の待ちでも EXPORT と submit の間の書き手は除けない)。koke-render は `Renderer::import_awaited_texture` と `Texture::writers_awaited`。kokewm-core の `vk_smithay` の `dmabuf_texture`(サンプルするクライアントの dmabuf の唯一の import の道)が印つきで import する。
  - blocker を通らずに sample される道: surface はすべて `new_surface` で pre-commit hook を持ち(cursor、subsurface、popup、layer、lock、DnD のアイコンも)、同期 subsurface の待ちは親の commit を止める。例外は B2-03 の fail-open(待ちを作れないか登録できない commit。資源が尽きたときだけ)で、そのバッファはどちらの待ちもなく sample されうる(B1-01 の前と同じ。害はそのクライアントの画素)。B2-UD2 を (a) にすれば閉じる(ユーザーが (a) を選び、直しの波 2 で閉じた)。explicit sync の commit のバッファの implicit fence は、blocker もフレームも待たない(linux-drm-syncobj-v1 が許す)。
  - 赤の試験(先に書いて赤を見た): koke-gpu の GPU の `foreign_input_awaited_by_the_caller_is_not_waited_for`(赤: 待ちが 1)と `targets_and_copies_still_wait_beside_an_awaited_input`(赤: 待ちが 2。描画先と copy の待ちを固める守りも兼ねる)、koke-render の GPU の `imported_textures_say_who_waits_for_their_writers`、kokewm-core の GPU の `vk_smithay::gpu_tests::client_dmabufs_are_imported_with_their_writers_awaited`(赤: 印がない)。`foreign_input_waits_for_pending_writer_once` は印のない入力の守りとして残した。
  - 文書: ADR-015 の追記(M2 の 2 と「M2 の Codex の見直し」の 1、3)、ADR-014 の追記の 5、`docs/architecture.md`、m3-plan の C2 の条件。
- **B1-03、B1-04、B1-06**(`spirv_iface`): row-major の行列は `stride × (行 − 1) + スカラー × 列` で数える。段の間は Location と Component(付けなければ 0)の組で照合し、Component が違えば断る。interface block のメンバー(配列と入れ子の struct の中も)に Location か Component があれば断る。フラグメントの出力は Location 0、Component 0、Index 0。見本のシェーダ 11 本を `shaders/contract/` に足し、README を「規則を 1 つ破るか、境界の値を固定する」に直した。試験: `rejects_a_row_major_matrix_past_128_bytes`、`row_major_matrix_push_bytes_cover_every_row`、`row_major_matrix_arrays_keep_the_member_layout`、`rejects_a_fragment_input_at_another_component`、`accepts_a_fragment_input_at_its_vertex_output_component`、`accepts_an_explicit_component_0`、`rejects_an_interface_block_member_with_its_own_location`、`rejects_a_member_component_nested_in_an_arrayed_block`、`rejects_secondary_blend_output`。
- **B1-05**: `<GpuDevice as CompletionSource>::completed` は、ロストの後は `last_submitted`、ほかの読みの失敗では WARN を出して前に読んだ点(`reported_completion`)。仕分けの案の `GpuPoint::ZERO` でなく、単調を保つ前の点にした。試験: `a_failed_timeline_read_completes_nothing_new`(守り: `after_a_device_loss_every_submission_counts_as_complete`)。
- **B1-07(前半)**: `begin_submission` は timeline の読みの失敗をそのまま返す。ロストの後は空きのスロットがあってもなくても `GpuError::DeviceLost` で、スロットを取らない。試験: `begin_submission_is_device_lost_when_every_slot_is_in_flight`、`begin_submission_is_device_lost_with_a_free_slot`。
- **B1-08**: `SyncFile::wait` は純粋な `poll_until` を通し、EINTR の後は残りの時間で待ち直す。期限の後は 0 の poll を 1 回。試験: `interrupted_polls_keep_the_original_deadline`、`an_interrupt_past_the_deadline_retries_once_without_blocking`、`an_interrupted_wait_without_a_timeout_waits_again_without_one`。
- **B2-01**: koke-gpu に `GpuDevice::max_texture_size()`(open のときに、各 `ImageFormat` の SAMPLED | TRANSFER_DST、OPTIMAL の `maxExtent` の最小を読む。`device/limits.rs` の `TextureLimits`)。`import_shm` は初回でも cached の道でも、プールを読む前に `ShmBuffer::check_copy` を通す。寸法がその最大を超えるか、写す行のバイトが最大のテクスチャを詰めた大きさ(`max.0 × max.1 × 4`)を超えれば `VkSmithayError::ShmTooLarge`。`copy_rows` の確保は `try_reserve_exact` にし、失敗は `ShmAllocation`(abort しない)。監査した unsafe のブロックは数も中身も変えていない。クライアントは切らない。試験: `an_shm_buffer_past_the_device_extent_is_refused_before_its_pool_is_read`(GPU)、`a_copy_past_the_byte_budget_is_refused`、`texture_limits_take_the_smallest_extent_of_the_formats`、`max_texture_size_fits_every_upload_format`(GPU)。
- **B2-04**: 同期 subsurface の commit は、木の上限には数えず、クライアント全体の上限(1024)に数える(`PendingFences::count_synchronized_commit`)。試験: `synchronized_subsurface_commits_past_the_client_limit_while_one_waits_disconnect_the_client`、`a_synchronized_commit_counts_against_the_client_only`。木ごとに数える案を退ける守り: `a_frame_of_synchronized_subsurfaces_that_wait_keeps_the_client`。testkit に `TestClient::attach_subsurface_buffer` を足した。
- **B2-05**: `mem_row_bytes` は 1 行が u32 に収まらなければ `InvalidSize`。試験: `memory_rows_too_wide_for_u32_are_an_error`。
- **B3-07**: TTY の hotplug の読みは、つながっていて、前と違うモニタを見せるコネクタ(または、まだモニタを見せたことのないコネクタ)だけを、セッションが DRM のマスターの間に probe して読み直す(`KnownMonitors::refreshed`、`HeadFacts::wants_probe_after`、`KmsDevice::probed_connector`、`KmsDevice::is_master`)。覚えるモニタは、マスターの間の読みでだけ替える。切断されたコネクタは今までどおり probe しない(S6a の約 0.7 秒の止まりは戻らない)。偽物の `FakeKms` は、新しいモニタの mode の一覧をマスターの probe で初めて読みに出すようにした。試験: `a_head_showing_another_monitor_is_probed_for_its_modes`、`a_monitor_read_while_paused_is_probed_after_the_activation`、`only_the_heads_showing_another_monitor_are_probed`、`a_monitor_plugged_in_lists_its_modes_once_the_master_probes_it`、GPU の `a_monitor_plugged_where_another_was_is_driven_in_its_own_modes` と `a_monitor_plugged_while_another_vt_is_shown_is_driven_in_its_own_modes`。
- **B3-10**: HDR static metadata block は、SM_0(Static Metadata Type 1)を述べるときだけ HDR のシンクにする。述べなければ `NoHdrSink`(Mutter と同じ)。checksum はカーネルに任せる(doc に理由)。試験: `a_block_without_static_metadata_type_1_is_no_hdr_sink`。
- **B3-11**: `choose` は、述べた値でも既定でも、frame average と最小を peak で切る。peak は上げない。proptest の免除(`edid_contradicts_itself`)を消した(proptest の regressions を 1 つ足した)。試験: `a_frame_average_the_edid_states_above_its_peak_is_cut_to_the_peak`、`a_minimum_above_the_peak_is_cut_to_the_peak`。
- **B4-01**: `SessionLockHandler::lock`(desktop をまだ隠していないとき)と `unlock`(`LockState::unlock` の前)が、保留の列を答えを待たずに順に流す(`app::input::let_held_go`)。入力は打った domain で届く。Codex の形(境ごとの明示の barrier)をとった。試験: `input_held_across_the_unlock_reaches_the_lock_and_not_the_desktop`、`a_click_held_across_the_unlock_reaches_no_window`、`input_held_across_the_lock_reaches_the_desktop_and_not_the_lock`、`a_release_held_across_the_lock_leaves_no_key_down`、`a_release_held_across_the_unlock_leaves_no_key_down`、`a_virtual_key_held_across_the_unlock_never_reaches_the_desktop`。
- **B4-03**: IM の commit は、serial が最後の (de)activation の後で、送った `done` の数を超えないとき(`fresh_from` から `dones` までの回る窓)だけ当てる。試験: `a_commit_counting_dones_not_yet_sent_is_dropped`、`the_window_of_fresh_serials_wraps`。決定 11 の許しを固める守り: `a_commit_racing_a_surrounding_text_done_still_applies`。
- **B4-04**: TTY の訳は、ボタンもキーと同じく libinput の seat の数で、seat の最初の press と最後の release だけを訳す(kokeWM の中の trait `SeatButtonCount`。Smithay の patch なし)。試験: `a_button_is_translated_on_the_seats_first_press_and_last_release`。
- **B4-05**: `KeyboardReset` は held のキーをいつも seat の press として流す。VK が押しているキーは事象なしで seat の持ち物にもなり、VK の release で上がらない。試験: `a_reset_holding_a_virtual_keyboards_key_makes_it_the_seats_too`。
- **B5-01**: 接続の 1 回の起床は 32 要求に答え、64 KiB を読むまで(空白の行も数える)。残りは `Status::Busy` → `PostAction::Reregister` で次の反復に。待ち受けは 1 回の起床で 16 まで accept する。試験: `one_serve_answers_at_most_the_request_budget`、`blank_lines_count_against_the_read_budget`、`a_client_that_pipelines_does_not_hold_the_loop`、`a_burst_of_connections_is_accepted_over_iterations`。
- **B5-02**: 残ったソケットの判定は非ブロックの connect 1 回(成功と EAGAIN は使用中、ECONNREFUSED だけが残り)。kokectl は接続から答えまでを別のスレッドで行い、全体に 1 つの期限をかける(切れたら終了コード 3)。kokectl の dev-dependency に rustix(`net`)を足した(`Cargo.lock` に 1 行。新しい crate も取得もない)。試験: `a_live_socket_that_takes_no_connections_is_left_alone`、`ask_gives_up_on_a_kokewm_that_takes_no_connections`。
- **B5-06(部分 1)**: 待ち受けのソケットは bind の直後の (dev, ino) を持ち、Drop はパスがまだ同じファイルのときだけ消す。試験: `closing_leaves_a_socket_that_replaced_ours`。
- **B10-02**: `policy_host_publish` は DIR を realpath で解き、リポジトリの `target/` の下(`target/` そのものではない)のときだけ空にして publish する。ほかは何も消さずに終了コード 2。試験: `publishing_refuses_a_directory_outside_target`(守り: `publishing_empties_a_directory_under_target`)。
- **B10-08**: `desktop-fingerprint.sh` は、バスかマネージャが答えないか形の違う答えを返すと、読めない事実として標準出力に何も出さずに 2 で終わる(理由は標準エラーに)。試験: `a_bus_that_cannot_answer_fails_the_run`、`a_silent_manager_fails_the_run`、`an_answer_out_of_form_fails_the_run`、`a_desktop_out_of_reach_is_never_unchanged`(元の試験は `an_unowned_bus_name_is_none` に)。波の `check-gpu.sh` の前に統合した。
- 文書: `docs/architecture.md`、ADR-005、ADR-008、ADR-014、ADR-015、ADR-017、ADR-019、ADR-020 の追記「M2 の Codex の見直し(2026-10-08)」、`docs/design/m2-plan.md` の 15.14、`docs/design/m3-plan.md` の 1.4、5 章、7.1、11 章、13.5。B10-06 は門の環境を Z12 に回したので、architecture.md の言い過ぎ(門が隔離を保証すると読める所)だけを直した。

### 9.3 門

- `scripts/check.sh`: 緑(`target/codex-fix/w1-integrate-check2.log`)。
- `scripts/check-cs.sh`: 緑(`w1-check-cs.log`)。C# のファイルは変えていないが、`policy-host.sh` の publish(手順 6)の回帰を見るため回した。
- `scripts/check-gpu.sh`: 緑(`w1-check-gpu.log`。GPU と core の試験 2278 本と e2e 296 本)。前後の `desktop-fingerprint.sh` は同じ(`fp-before.txt`、`fp-after.txt`、`fp-compare.txt`: unchanged)。
- TTY の回帰: 波 1 の critical の直し(B1-02、B2-01、B5-01)は、セッションの始めと終わり、VT、KMS の commit、libinput のどれにも触れない。6 章の 3 により S7a に入れる。B3-07(コネクタの読み)と B4-04(libinput のボタン)は major と minor なので S7a で見る(m3-plan 7.1)。
- 計測: B1-02 は 1 つの矩形の道を変えず、B2-01 は写しの本体を変えない。計測を回し直すかは 10 章(B1-UD2 と B2-UD3)。
- B1-01 の改め(9.2)の後: koke-gpu と koke-render の GPU の試験(350 本)、kokewm-core の GPU の試験(1932 本)、3 つの crate の lib の試験、`cargo fmt --check`、clippy(`-D warnings`。試験の feature ありとなし)が緑。kokewm-core の GPU の全体を 4 回回し、2 回で `app::gpu_tests::map_render_destroy_200_back_to_baseline` が memfd 12 → 13 で落ちた。shm だけの試験で改めた道を通らず、単独で 5 回と後の全体の 2 回は緑なので、m1b-plan の G3b に記録した同じ試験の memfd の数の揺れとみる。改めの後の最終の門: `scripts/check.sh` が緑(`target/codex-fix/w1-final-check.log`。試験 2597 本、失敗 0)、`scripts/check-gpu.sh` が緑(`w1-final-check-gpu.log`。GPU と core の試験 2282 本(改めの 4 本を含む)と e2e 296 本)、前後の `desktop-fingerprint.sh` は同じ(`fp2-before.txt`、`fp2-after.txt`、`fp2-compare.txt`: unchanged)。`check-cs.sh` は、最後の緑の後に C#、`proto`、ホストのファイルが変わっていないので回し直していない。

## 10. 直しの波 1 の後の問いへのユーザーの決定(2026-10-08)

波 1 の後に聞いた問いに、2026-10-08 にユーザーがすべて推奨どおりに答えた(「推奨のまま」)。問いの形はそのまま残し、各項の【決定】に答えと当て方を書いた。当てた直しは 11 章(波 2)。

### 10.1 マージに関わるもの

1. **B3-UD1: B3-01 を drm-ffi の写しと patch で直すか**(依存の変更。ADR-007、ADR-002 決定 3 と同じ種類の決定)。
   - (a) drm-ffi 0.9.1 をレジストリから `third_party/drm-ffi` に写し(ネットは要らない)、`[patch.crates-io]` で差す。B3-02 の本当の直しと、同じ形の `get_resources` などの直しも同じ patch に。`check.sh` に逆当ての検査。(a) なら、セッションの始めのコネクタの読みに触る critical の直しなので、マージの前に短い TTY のセッション(6 章の 3)。
   - (b) 直さず、潜んだ upstream の UB として記録し、Z1、Z11 で追う。確かな critical なので、マージの条件 2 の例外をユーザーがはっきり受け入れる。B3-02 は局所の緩和だけ(案は用意した)。
   - 【推奨: (a)】付けて聞くこと: 赤の試験のために Miri を入れるか(nightly に `rustup component add miri`。ネットの取得。推奨: 入れる)、upstream へ報告するか(推奨: マージの後に決める)、B3-09 の loop の上限も同じ patch に入れるか(推奨: 入れない)。
   - 【決定: (a)】波 2b で、drm-ffi 0.9.1 を `third_party/drm-ffi` に写して `kokewm.patch` を当てた(11.2。ADR-002 と ADR-007 の追記、`third_party/drm-ffi/README.md`)。依存の版のピン(`=0.9.1`)と依存の表は変えない。B3-02 の局所の緩和(波 1 の作業者の案)は当てていない。付けて聞いたことは、ユーザーに示した推奨どおり: Miri は入れない(ネットの取得を避け、コードとカーネルの読み合わせで確かめた。仕分けの記録の推奨は「入れる」だったが、ユーザーへの問いでは「入れない」を推奨として示し、それが承認された)、upstream へ報告するかはマージの後に決める、B3-09 の loop の上限は入れない(Z1 で upstream を見る)。セッションの始めのコネクタの読みに触る critical の直しなので、マージの前に短い TTY のセッションをする(14 章)。
2. **Smithay の patch の問い**(ADR-002 決定 3 と M2 の追記で、patch はユーザーの決定で入れてきた。B6 の記録は 4 つをまとめて 1 度に決め、Z1 の前に足すか Z1 でまとめて当てるかを揃えることを勧める)。
   - **B2-UD1(B2-02、確かな major)**: (a) main の前に patch 5 として入れる(1 日ほど)、(b) 既知の不具合として記録し、Z1 で upstream の形を見てから当てる(赤の試験を Z1 の条件に)。【推奨: (b)】(b) は確かな major を残すので、マージの条件 2 の例外として受け入れることになる(推論: 計画 9 章の条件 2 による)。【決定: (b)】M2 では直さず、M3-0 の Z1 で直す。マージの条件 2 の例外としてユーザーが受け入れた(5 章)。ADR-015 の追記(Codex の見直しの 3)と m3-plan 5 章の Z1 の条件に書いた。
   - **B3-UD2(B3-03、minor)**: (a) patch を足す(1 日)、(b) seatd の構成(ADR-016 の logind の構成の外)の既知の制限として記録し、Z1 で見直す。【推奨: (b)】【決定: (b)】記録だけ。Z1 で upstream の libseat の扱いを読み直す(m3-plan 5 章)。
   - **B6-UD1(B6-05、確かな major)**: (a) patch を足す(既定で何もしない `decoration_destroyed` のフック 1 つ。upstream に出せる形)、(b) 記録して Z1 で決める(マージの条件 2 の例外として受け入れる)、(c) `zxdg_decoration_manager_v1` を kokeWM が自分で実装する(約 150 行)。(a) か (c) なら、SSD を外すのは破棄の次の commit(推奨)か、configure の ack か。【推奨: (a)】【決定: (a)、破棄の次の commit】波 2b で Smithay の patch 5 を足した(11.2。ADR-002 の追記、`third_party/smithay/README.md`)。
   - **B6-UD2(B6-06、minor)**: (a) patch を足す(0.5 日)、(b) 記録して Z1 で決める、(c) 入れない。【推奨: (b)】【決定: (b)。Z1 で patch を当てて直す】B6 の仕分けの赤の試験を Z1 の条件にした(m3-plan 5 章)。
3. **B9-UD1 と B6-UD3: ホストが答えと一緒に送る付随の命令を、その答えの一部とするか**(ADR-018 決定 2、3、7 の契約の問い。B9-01 と B6-03 の残り)。
   - (a) 今の意味(付随の命令はホスト自身の命令として当たる)を ADR-018 決定 3 に追記し、`IPolicy.cs` の doc と failover の module doc に書き、固める試験を足す(0.1 日ほど)。v2 の形は Z7 で決める。
   - (b) 今 v1 の中で丸ごと無にする(契約の変更。1–1.5 日)。
   - (c) 記録だけ。
   - 【推奨: (a)】マージは止めないが、ADR-018 はマージで確定するので、それまでに (a) か (c) かの答えが要る。
   - 【決定: (a)】今の意味を ADR-018 の追記(Codex の見直しの 3)に書いた。v2 の形(答えに命令を持たせる、捨てた答えをホストに知らせる、M4 の群で activation の付随の命令をなくす)は M3-0 の Z7 で決める。B6-UD3 の SDK の変更は M3 の H1 の条件。(a) のうち、`IPolicy.cs` の doc、failover の module doc の 1 文、今の意味を固める試験(仕分けの案の `commands_sent_ahead_of_a_late_answer_still_apply`)は、マージの前に入れた(14 章の 3)。

### 10.2 振る舞いを変える直し(マージは止めない)

1. **B2-UD2(B2-03)**: fence の待ちを作れないときの振る舞いを、fail-open(m1a-plan 第 7 版と architecture.md の「anvil と同じ」)から fail-closed(クライアントを `wl_display.no_memory` で切る。wlroots と同じ)に変えるか。(a) implicit も acquire point も、(b) acquire point だけ。【推奨: (a)】直しの案は用意した(未統合)。B1-01 の改め(9.2)の後は、fail-open の commit のバッファをフレームも GPU で待たない。(a) ならこの穴も閉じる。【決定: (a)】波 2 で入れた(11.2。ADR-015 の追記の 4)。
2. **B4-UD1(B4-02)**: (a) unlock の前に、lock の surface に流したキーを合成の release で閉じる(desktop の enter の keys は空。修飾子を押したまま unlock すると押し直すまで上がった扱い)、(b) 直さず ADR-017 決定 6 に記録だけ。【推奨: (a)】約 10 行で、案は用意した(未統合)。(b) でもマージの条件には響かない。【決定: (a)】波 2 で入れた(11.2。ADR-017 の追記の 5)。

### 10.3 M3-0 と M3 へ回すもの(推奨は「回す」。止めない。【決定: すべて回す】)

1. **B5-UD1、B5-UD2(B5-03、B5-04)**: 終了でサービスに SIGKILL まで送って刈るか、失敗した起動のプロセスグループを終わらせてから次を起こすか(ADR-020 決定 1 を変える)。【推奨: どちらも M3 の H4 に回す】あわせて今決めておきたいこと: group を終わらせるのは「失敗して起こし直す起動」と「Terminate を送った起動」だけにし、clean exit と restart=never では触れない(推奨: この範囲で決め、ADR の追記に書く)。【決定: どちらも H4 に回す。範囲も推奨どおりに決めた(ADR-020 の追記)】
2. **B6-UD4(B6-04)**: M3 の新しい小項目(R4b の候補。R4 の隣で N3 と一緒。0.5–0.75 日)に回してよいか。m2-plan の A5 の設計を変える。【決定: R4b に回す】
3. **B10-UD1(B10-10、B10-13 の消失の側)**: M3 の新しい小項目(R2b の候補。ネストのホストの頑丈さ。0.75–1 日)に回してよいか。**B10-UD2**: inhibitor の active / inactive を反映するか、seat が出直したら bind し直すか(ADR-013 の M2 決定 2 と ADR-017 の結果を変える)。【推奨: 変えない】【決定: B10-10 と B10-13 の消失の側は R2b に回す。B10-UD2 は変えない】
4. **B3-UD4(B3-05)**: M3-0 の新しい小項目(Z16 の候補。0.5 日。S7a の前)に回してよいか。【決定: Z16 に回す】
5. **B7-UD1(B7-02 の後に残る振る舞い)**: 電源を切ったシリアルのあるモニタを動いている間に別のコネクタへ挿し替えると、新しいコネクタで点く。(a) 消す、(b) 記録だけ(architecture.md と ADR-019 決定 4 の追記)。【推奨: (b)】【決定: (b)】ADR-019 の追記と architecture.md に振る舞いとして書いた。消すかは M3 の計画のときの候補(m3-plan 11 章)。
6. **B10-UD3(B10-06)**: Z12 で門の環境を作るとき HOME も移すか。【推奨: 移さない(runtime の dir とバスだけを `target/gate-run` に)】【決定: 移さない】

### 10.4 その他(止めない。【決定: 推奨どおり】)

1. 計測: B1-UD2 は B1-02 の後の 4K の upload の計測を「回さない」、B2-UD3 は B2-01 の後に `measure_shm_copy`(CPU だけ、release、`capped.sh --mem 8G`)を 1 回回して 7.91 GB/s と比べることを勧める。回すかを決める。【決定】B1-UD2 は回さない。B2-UD3 の測り直しは、M3-0 の S7a の基準線(m3-plan 7.1 の s7a-baseline。shm の写しの p99)が兼ねる。
2. m3-plan 11 章の候補に足すか(推奨: 足して M3 の計画のときに決める): 合成器の fd 表(RLIMIT_NOFILE、クライアントごとの fd の上限)とクライアントごとの shm の読みの予算(B2-UD4)、wayland-backend の rs サーバが 1 つのクライアントを WouldBlock まで読む loop の占有(B5-UD3)。【決定: 足す】m3-plan 11 章に候補として書いた。(2026-11-27: 合成器の fd 表の候補は、接続ごとの上限の値と理由を書いた。1 つのプログラムの多くの接続は縛らないので開いたまま: judgment-log 145.3 の J-11181、J-11211)B5-UD3 は Z1 で上流の wayland-backend を読む(m3-plan 5 章)。
3. B3-UD5(後で。Z2 のとき): B3-06 の残る穴を commit の世代の照合(drm-ffi、drm-rs、Smithay の変更)で閉じるか。Z2 のときに聞く(変わらない)。

### 10.5 知らせること(答えは要らない)

- **B1-01**: koke-gpu の既定は、サンプルする外部の入力の書き手を GPU で待つ形になった(architecture.md の「サンプルした外部の入力は描く前には待たない」を覆した。ADR-015 の追記。決定は変えない)。ただしクライアントの dmabuf は書き手を呼び手が待つ import にしたので、kokeWM のフレームはクライアントのバッファを GPU で待たない(統合のレビューで改めた。9.2)。不正なクライアント(release の前にバッファを書き直す)は、前と同じく自分の画素を崩すだけで、全部の出力のフレームを止めない。GL の合成器や wlroots の Vulkan のレンダラは GPU でも待つので、そこは違う。
- **B3-10、B3-11**: HDR を受けるのに EDID が Static Metadata Type 1 を述べることを求め、述べた frame average と最小も peak で切る(B3-UD3 の推奨どおり直した)。ユーザーの 3 枚の振る舞いは変わらない(DP-2 は SM=0x01 で 1107 / 972 と矛盾しない。DP-4 と HDMI-A-2 は HDR の block を持たない)。
- **B10-02**: `policy-host.sh publish DIR` は `target/` の下だけを受ける。`target/` の外(インストール先など)へ publish したいときは聞く。
- **B10-08**: 偽の `--root` でバスに触れずに回す形(m2-x3 のスパイク)は、今は 2 で断られる。`--without-bus` のような切り替えは要るときに決める。
- **暦**: 4 章の止める点(直しに暦で 3 日)を超える見込み。束ごとの暦の見積りの和は 7.75–11.5 日(推論。束をまたいで並べれば縮む)。波 1 と波 2 は、見直しと同じ日に統合まで済んだ。

## 11. 直しの波 2(2026-10-08)

### 11.1 組み方

波 1 のコミット(e1b4cb6)の後、7 つの単位を worktree(`target/wt-*`。どれも e1b4cb6 から)で並べ、本体に統合した。5 つは波 1 の後に残った確かな minor と B6-01、B8-01 の単位(波 2)、2 つは 10 章のユーザーの決定で入った単位(波 2b)。B2-03 と B4-02 は、波 1 の作業者が用意した案を本体で当て直した。単位の間でコードのファイルは重ならない。作業者の差分と赤のログは `target/codex-fix/`(`w2-*.patch`、`w2b-*.patch`、`*-logs/`)、作業者ごとのレビュー役の記録は `*-rv-logs/`。

| 単位(worktree) | 指摘 |
|---|---|
| `wt-wm-shell` | B6-01、B6-02、B6-03(Rust の側)、B9-02 |
| `wt-lock-render` | B8-01、B8-02、B8-03 |
| `wt-procs` | B5-05、B5-06(部分 2)、B5-07、B5-08、B5-09、B5-10、B10-X1(読みの側) |
| `wt-outputs` | B7-02、B7-03、B7-04、B7-05、B7-06 |
| `wt-devtools` | B10-03、B10-04、B10-05、B10-07、B10-09、B10-11、B10-12、B10-X1(戻しの側) |
| `wt-drm-ffi`(波 2b) | B3-01、B3-02 |
| `wt-smithay-deco`(波 2b) | B6-05 |
| 本体(波 1 の案) | B2-03、B4-02、B5-02 の kokectl の試験 |

作業者が別の差分として置いた任意の分も、統合で入れた: B8-01 の多層の守り(`w2-lock-render-B8-01.patch`)、B8-02 の koke-gpu の `compile.sh`(`w2-lock-render-B8-02.patch`)、B5-09 のループを通した L2(`w2-procs-B5-09-loop.patch`)、B7-02 の GPU の L2(`w2-outputs-B7-02-L2.patch`)、B10-X1 の戻しの側(`w2-devtools-B10-X1.patch`)、B5-02 の kokectl の終了コード 3(`w1b-ipc-B5-02-exit3.patch`)。

### 11.2 直したこと

赤は、どれも直す前の木で落ちるのを見た(`target/codex-fix/w2-*-logs/` と `w2b-*`)。「(赤)」を付けない試験は守り。

- **B6-01**(`wm::stack`): 重なりの regroup は、窓ごとに親を 1 回だけ聞いて(lower は 2 回)家族の forest を作り、明示のスタックで並べる(O(n log n)、再帰なし)。親の鎖の輪は鎖ごとに 1 回の歩みで見つけ、輪の窓だけが親を失う(輪に流れ込む窓は親を保つ)。Codex の再帰の形は、深さ 10⁵ の鎖でスタックが溢れ、固まるのが落ちるに変わるのでとらなかった。試験: `regroup_asks_each_window_for_its_parent_once`、`lower_asks_each_window_for_its_parent_a_bounded_number_of_times`(どちらも赤。2048 段の鎖)、`a_deep_chain_regroups_without_recursion`(10 万段)、前の形を写した参照と比べる proptest `regroup_and_lower_keep_the_family_order`(作業者が 5 万例、レビュー役が 2 万例を 1 回ずつ)。
- **B6-02**(`app::windows`、`wm::windows`): 窓が unmap か destroy すると、その dialog を、その窓が map していた間の親(なければ親なし)へ渡す(xdg-shell の `set_parent` の言うとおり)。wm の側は `Windows::hand_dialogs_up`(1 回の regroup)、クライアントの role の側は app の層で `XdgToplevelSurfaceRoleAttributes::parent` を書き換える(Smithay の patch なし。Codex の `reparent_children` はとらなかった)。ポリシーには、クライアントの `set_parent` と同じく知らせない。unmap した窓はもう親でないので、その窓を前の dialog の dialog にしても `invalid_parent` で切られない。試験: `a_dialog_of_an_unmapped_window_becomes_a_dialog_of_its_parent`、`a_dialog_of_a_destroyed_window_becomes_a_dialog_of_its_parent`、`an_unmapped_window_may_become_a_dialog_of_its_former_dialog`(どれも赤)、`a_client_with_dialogs_of_dialogs_disconnects`、wm の `the_dialogs_of_a_window_that_unmaps_or_goes_are_handed_to_its_parent`。
- **B6-03**(`app::activation`): ポリシーが許した activation は、その答えのときにもう一度、map、lock、打鍵の門を通す(`Waiting::Allowed`。ポリシーには聞き直さない)。答えを待つ間に打ち始めていれば止め(`Typing`)、lock の間なら解除まで、unmap していれば map まで待つ。ホストの答えでも、期限での FloatingPolicy の答えでも同じ。試験: `typing_that_starts_while_the_host_decides_an_activation_holds_it_off`、`an_activation_the_host_allows_during_a_lock_applies_after_the_unlock`、`an_activation_the_host_allows_after_its_window_unmapped_waits_for_the_map`(どれも赤)。C# の `Workspaces` が Allow の前に送る命令は止まらない(10.1 の 3。ADR-018 の追記)。
- **B9-02**(`app::policy::failover`): 期限内でも、要求と種類の違う答え(activation への配置など。契約を破るホスト)は答えのないものとし、持っていた代わりの答えをその場で当てる(WARN「the policy answered a request with a reply of another kind」)。`Arbiter` と `Remote` は変えない(期限内の答えなので、ADR-018 決定 4 の逃した数は 0 に戻る)。試験: `an_answer_of_another_kind_is_answered_in_its_stead`、`an_activation_answered_with_another_kind_is_decided_by_floating_policy`(どちらも赤)。
- **B8-01**(`app::lock`、`app::cursor`): `lock_began` は、Smithay の leave と同じく、クライアントの cursor の求めを既定の形に戻す(`cursor_requested(default_named)`。ポインタのフォーカスなしで set_cursor したクライアント: 自分の DnD の source、xdg_popup の grab の下)。多層の守りとして、lock の間の `scene_cursor` は lock のクライアントの cursor surface だけを描き、ほかは既定の形にする(`drawn_over_lock`。Z1 で Smithay の set_cursor の規則が変わっても閉じたまま)。drag icon の半分は取り下げのまま(`lock_began` が DnD を取り消す)。Codex の renderer の filter はとらなかった(lock のクライアント自身の cursor も消すため)。試験: `a_cursor_surface_a_drag_source_set_is_not_drawn_over_the_lock`、`a_cursor_surface_set_under_a_popup_grab_is_not_drawn_over_the_lock`(どちらも赤)、`a_drag_and_its_icon_end_when_the_screen_locks`、多層の守りの `only_the_lock_clients_cursor_surface_is_drawn_while_locked`(守りのない木で赤)。
- **B8-02**(`scripts/compile-shaders.sh`、`crates/koke-gpu/shaders/compile.sh`): すべてのモジュールを OUT_DIR の中の一時のディレクトリで作って `spirv-val` を通し、全部が通ったときだけ OUT_DIR に移す。失敗した実行は OUT_DIR をそのまま残す。試験(偽の glslc と spirv-val を PATH の先頭に置く): koke-render の `compile_shaders_leaves_out_dir_alone_when_validation_fails`(赤)と `compile_shaders_replaces_every_module_when_all_pass`、koke-gpu の `compile_leaves_out_dir_alone_when_validation_fails`(赤)と `compile_replaces_every_module_when_all_pass`。
- **B8-03**(koke-render の `plan`): `EncodePush::new` は、PQ の encode の scale(reference white / 10000 cd/m²)が f32 で有限でなければ `ContractError::OutOfBounds` を返し、`plan` はパスを計画する前にフレームを断る(reference white が約 3.4e42 cd/m² 以上。ADR-014 決定 4 の「暗黙の契約は記録の前の実行時の検査に」)。f32 で 0 に丸まる scale は受ける(CPU の encode と同じ 10 bit のコード)。試験: `a_reference_white_beyond_f32_is_a_contract_error`(赤)、`representable_reference_whites_push_their_scale`、`a_reference_white_below_f32_pushes_a_zero_scale`。
- **B5-05**(`app::services`): 起こしたプロセスの終わりを見張れない(pidfd か源の登録の失敗。fd が尽きたときなど)なら、すぐにそのプロセスグループに SIGKILL を送り、SIGCHLD で刈る(`Services::reap_unwatched`。ループのスレッドは待たない)。次のインスタンスと並んで動かない。試験(`Services::fail_exit_watches` で EMFILE を入れる): `a_service_whose_exit_cannot_be_watched_is_killed_and_reaped_before_it_starts_again`、`a_program_whose_exit_cannot_be_watched_is_killed_and_reaped`(どちらも赤)。
- **B5-08**(`app::services`): 刈ったインスタンスの SIGKILL のタイマを外す(同じ pid を取った後のプロセスに会わない)。試験: `a_reaped_instance_disarms_its_kill`(赤)。module doc の終了の SIGKILL の言い過ぎ(終了は SIGTERM だけ。B5-03)も直した。
- **B5-06(部分 2)**(`app::runtime`): 終了の手順で、IPC のソケットを Wayland の listener(表示名の `<name>.lock` の flock を持つ)より先に閉じて消す。flock が IPC のソケットの生涯を覆い、同じ表示名の別の kokeWM が同じパスに bind できる前に消える。安い赤の試験はない(終了の試験は GPU の門の下。レビューで見た)。
- **B5-07**(`app::launch`): 起こす子(サービス、バインドのプログラム、`--run`)は、0–2 と渡す fd(fd 3 の端と fd 4 からのソケット)のほかの fd を持たない。`/proc/self/fd` を列挙して `posix_spawn` の file action で閉じる(`close_other_fds`。kokeWM が CLOEXEC なしで継いだ fd、たとえば flock(1) のロックも)。fd の上限より上の fd(開いた後に上限を下げた)は file action で名指せないので、WARN を出して開いたままにする。作業者は `add_close` の EBADF に頼ったが、レビュー役が nix の `add_close` はそれを報告せず、glibc が起動ごと断ることを確かめ(`w2-procs-rv-logs/probe-nix-add-close.log`)、上限を先に見る形に直した。`posix_spawn_file_actions_addclosefrom_np` の FFI は足していない(kokewm-core に unsafe を置かない)。試験: `a_child_gets_no_fd_the_compositor_did_not_hand_it`、`a_run_client_gets_no_fd_the_compositor_did_not_hand_it`(どちらも赤)。
- **B5-09**(`config::watch`): 見張りは、設定のディレクトリの名前を親のディレクトリでも見て、変化のたびに追い直す(ディレクトリの rename、削除と作り直し、ディレクトリの symlink の付け替え)。`config.toml` のリンクは鎖の終わりまで、先がまだなくても追う。親そのものが消えれば見張りは止まる。試験: `a_directory_made_again_in_its_place_is_watched`、`a_removed_directory_made_again_is_watched`、`a_linked_directory_pointed_elsewhere_is_followed_there`、`a_link_to_a_file_not_made_yet_is_watched_where_it_points`(どれも赤)、`files_beside_the_directory_are_not_changes`、ループを通した L2 の `app::config::tests::a_configuration_directory_made_again_is_reloaded`(赤)。
- **B5-10**(`app::xwayland::sockets`): X のロックとソケットの引き継ぎは、判定したファイル(ロックは読んだ fd のもの)だけを inode で消す。判定の後に別の X サーバが置いたものは残し、その番号を飛ばす。試験: `leaves_a_lock_put_in_place_of_the_stale_one_it_read`(赤)。
- **B10-X1**(`app::env_import::user_managers`、`scripts/u4-session.sh`): `systemctl --user show-environment` の行を、値だけの引用(`KEY=$'value'`。systemd の `print_variable`)でも、古い systemd の行全体の引用でも読む。`u4-session.sh` の戻しのコマンドは、systemd の引用のまま行を渡す(前は `'…'` で包み、文字どおりの `$'…'` をマネージャに書きえた)。S7a の前に直す約束(m3-plan 7.1)を果たした。試験: `reads_lines_whose_value_systemd_quoted`、`refuses_a_listing_it_cannot_read`(どちらも赤)、e2e の crate の `the_restore_advice_keeps_systemds_quoting`(赤)。
- **B7-02**(`app::profiles::wishes`、`app::tty::hotplug`): シリアルのあるモニタが別のコネクタへ移ると、その実行中の変更と電源がついて行く(`OutputWishes::followed`。profile と同じく make、model、serial で比べる)。ついて行くのは前の head が去ってからで、同じ make、model、serial を見せる head がほかにつながっている間(双子、電源を切って切断を保留している古い head)はついて行かない。セッションの変更(コマンドライン、`kept_color`)はコネクタごとのまま。試験: `a_monitor_moved_to_another_connector_keeps_its_runtime_changes_and_power`、`a_monitor_is_followed_only_once_its_old_connector_went`、`a_monitor_is_followed_when_another_took_its_old_connector`(どれも赤)、`twins_with_one_serial_keep_their_changes_apart`、`a_monitor_without_a_serial_and_the_sessions_changes_stay_with_their_connector`、GPU の L2 の `a_monitor_moved_to_another_connector_keeps_its_runtime_scale`(hotplug の呼び出しを外すと赤)。
- **B7-03**(`app::tty::power`): フリップを待つ間に DPMS で切り、そのフリップで KMS が切りを断れば、head を点いたまま(CRTC は前のフレームを見せる)にし、切りの望みを外す(`unwish_power_off`。すぐ断られたときの `unwish_refused` と同じ。ADR-019 決定 2)。マスターを失った装置と pause の装置は、前のとおり activation に任せる。偽物に `FakeScanout::fail_next_turn_off` を足した。試験: `a_head_whose_crtc_kms_refuses_to_turn_off_at_its_flip_stays_on`(赤)、`a_head_that_loses_master_while_turning_off_stays_off`(変異で落ちるのを見た)。
- **B7-04**(`app::profiles::file`): 最初の `outputs.toml` は、隣の `outputs.toml.kokewm-first` に丸ごと書いて sync し、hard link で置く(何か、先のない symlink もあれば触れない)。途中の失敗で壊れたファイルを残さない。tempfile の依存は足していない(std の `hard_link`)。試験: `the_first_file_appears_only_whole`(赤)、`the_first_file_is_not_written_over_a_dangling_symlink`。
- **B7-05**(`app::profiles::file`): `--save` は symlink の鎖を終わりの名前まで追い(先がまだなくても)、その隣に書いて rename する。先のディレクトリがないリンクは断り(作らない)、輪(40 を超える鎖。カーネルの MAXSYMLINKS と同じく `ELOOP`)も断る。試験: `a_save_through_a_dangling_symlink_writes_its_target`、`a_save_through_two_dangling_links_writes_the_last_target`、`a_save_through_a_link_into_a_missing_directory_is_refused`(どれも赤)、`a_save_through_a_symlink_loop_is_refused`、`a_save_follows_a_chain_of_forty_symlinks`。
- **B7-06**(`app::tty::outputs` の試験): 単体試験の `Holder::adopt` に、装置の head が分け合う帯域(点いた head の mode の幅 × 高さ × refresh の和)の上限を足し、`roll_back` の 2 つの枝(断られた head 自身が前の駆動に戻る、断りの前に点いた head を消し直す)を通した。製品のコードは変えていない。試験: `a_head_refused_for_the_bandwidth_is_driven_again_as_it_was`、`a_head_turned_on_before_the_refusal_is_turned_off_again`。仕分けの変異 2 つは、どちらもこれで落ちる(`w2-outputs-logs/mutation*-B7-06.log`)。
- **B10-03**(`scripts/tty-run.sh`): `stop_suspends` と `stop_sudo_keepalive` は `end_helper` で、背景の subshell を止め(STOP)、それが待つ手順(sleep、rtcwake)に TERM、subshell に TERM、CONT の順で終わらせる。subshell がまだこのシェルの子のときだけで、終わっていれば待つだけ(PID を取った別のプロセスに触れない)。root で走る手順は TERM を断りえ、logind に頼んだ suspend はそれでも起きる。試験: `stopping_the_suspends_ends_the_step_the_driver_waits_on`、`stopping_the_sudo_keepalive_ends_its_sleep`(どちらも赤)、`stopping_ended_suspends_leaves_a_process_that_took_their_pid_alone`。
- **B10-04**(`backend::nested::host`、`app::entry`): ネストの起動の Wayland の roundtrip(registry、既定の dmabuf feedback、形式の probe)は、どれも 5 秒の期限(`AnswerDeadline` の timerfd と `roundtrip_within`。TTY が seat を待つのと同じ長さ)で待ち、過ぎれば `HostError::Unanswered` で終了コード 5。起動の間は `app::entry` がシグナルをブロックしているので、待つ間の Ctrl+C は遅くとも期限で効く。probe の roundtrip も同じ期限で、片付けもする。試験: `a_host_that_never_answers_ends_the_start_up_at_the_limit`、`a_probe_the_host_never_answers_ends_at_the_limit`、`launch_error_exit_codes`(どれも赤)。
- **B10-05**(`tty-run.sh`、`nested-run.sh`、`u4-session.sh`): 後片付けは、ログの PID のプロセスグループのうち、スクリプトのセッションの中のもの(`pgrep -s 0`)だけを終わらせる。kokewm とクライアントはそのセッションにいる(クライアントは自分のグループで動き、自分のセッションは作らない)ので、別のセッションの同じ番号のグループは、PID を取り直した別のプロセスのもの。試験: `the_cleanup_ends_only_client_groups_of_the_runs_session`(赤)。
- **B10-07**(`u4-session.sh`): systemd のユーザーのマネージャの環境を読めないこと(`manager_snapshot` の失敗)と、見る変数が 0 個であることを分ける。前に読めなければ始めない。後で読めなければ `imported-after.txt` を作らず、要約が読めなかったことと確かめ方を出す。試験: `a_run_does_not_start_when_the_managers_environment_cannot_be_read`、`the_summary_warns_when_the_managers_environment_cannot_be_read_after_the_run`(どちらも赤)、`a_manager_without_the_variables_is_an_empty_snapshot`。
- **B10-09**(`backend::nested::host`): ホストの dmabuf feedback の format_table は、tranche の u16 の索引が届くところ(65536 項目 × 16 バイト = 1 MiB)までしか読まない。ホストの言う size は信じない。試験: `a_format_table_is_read_only_as_far_as_u16_indices_reach`(赤)。
- **B10-11**(`testkit::sandbox`): `Sandbox::contains` は成分ごとに歩き、根の下の symbolic link(ディレクトリのリンク、まだない部分の後ろ、Wayland のソケットのリンク)と、まだない部分の後の `..` を断る。呼んだときのファイルを見る検査で、競る相手を防ぐものではない(試験の準備の誤りを捕まえる)。試験: `check_refuses_a_path_through_a_symbolic_link`(赤)。
- **B10-12**(`scripts/check-forbidden.sh`): 名前で選ぶファイルに、`.desktop`、`.service`、`.socket`、`.rules`、`PKGBUILD`、`.install`(コメントは `#`)と `.xml`(`<!--`)を足した。試験: `the_check_fails_on_session_service_and_package_files`(赤)。
- **B3-01、B3-02**(`third_party/drm-ffi`。波 2b): crates.io の drm-ffi 0.9.1 の `.crate` の中身をそのまま写し、workspace の `[patch.crates-io]` で kokewm-core、Smithay、drm 0.14.1 の依存をそこへ向けた(依存の版と表は変えない。`Cargo.lock` は drm-ffi の source と checksum が消えるだけ)。patch はどれも MIT で upstream に出せる形: 1) `get_connector` の `tmp_mode` を `let mut` にして `addr_of_mut!` で渡す(B3-01)。2) 2 回の ioctl の包み 10 個は、受け皿に入りきらない数が返ったら測り直して問い直し(満たす呼び出しは 8 回まで。超えたら `EAGAIN`)、カーネルに渡す property の数を ID と値の受け皿の capacity の小さい方にし、書き込み先を `as_mut_ptr` から取る(B3-02 と、確かめ役が見つけた同じ形)。3) 試験の継ぎ目(crate 自身の試験のビルドだけ ioctl を偽のカーネルへ渡す)と試験 25 本。2 の赤は、継ぎ目だけを足した写しで 1 本ずつ見た(11 本が `Vec::set_len` の事前条件で abort し、3 本が別の形で落ちた)。1 の UB は Miri でしか見えず、Miri はまだ入れていない(10.1 の 1)。`check.sh` は写しの試験(`cargo test --offline -p drm-ffi`)と patch の逆当てを回す。B3-09 の loop の上限は入れていない。詳細は `third_party/drm-ffi/README.md`、ADR-002 と ADR-007 の追記。
- **B6-05**(Smithay の patch 5、`app::decoration`。波 2b): Smithay の `XdgDecorationHandler` に、既定で何もしない `decoration_destroyed` を足し、クライアントが zxdg_toplevel_decoration_v1 を壊したときに呼ぶ(toplevel を先に壊す orphaned の誤りとクライアントの離脱では呼ばない)。kokeWM は KDE の release と同じく xdg の装飾と希望を外して交渉し直し(client-side。configure を送る)、`Negotiation` の `Withdrawal` で次の commit から装飾しない(`CompositorHandler::commit` が `window_committed` の前に `decoration_committed` を呼ぶ)。作り直して server-side になれば戻る。試験: `a_destroyed_xdg_decoration_leaves_the_window_to_its_client`、`a_decoration_destroyed_before_the_first_commit_decorates_nothing`(どちらも patch の前は赤)、`a_decoration_made_again_before_the_commit_keeps_the_window_decorated`、`a_kde_decoration_keeps_the_window_decorated_when_its_xdg_one_goes`、`a_toplevel_destroyed_before_its_decoration_is_an_error`、`a_decorated_window_goes_with_its_decoration`。詳細は `third_party/smithay/README.md` の 5、ADR-002 の追記、architecture.md の「装飾」。
- **B2-03**(`app::implicit_sync`、`app::deferred`): 待ち(implicit の WRITE の fence か acquire point)を作れない(fd の dup、eventfd)なら、二度と立たない旗の `FenceBlocker` でその commit を止め、クライアントを `wl_display.no_memory` で切る。ループに登録できなければ、`process_deferred` が idle で `FenceWait::abandon` を呼び、待ちの持つ commit を当てずにクライアントを切る(implicit も acquire point も。B2-UD2 の (a))。波 1 の作業者の案(`w1-client-fences-B2-03.patch`)を、波 1 の後の木に合わせて当て直した。試験: `a_commit_whose_fence_wait_cannot_be_registered_is_never_applied_and_its_client_is_cut`(前の `a_commit_whose_fence_wait_cannot_be_registered_does_not_wait_for_another_event` を改めた)。作れない側(`Err` の腕)は試験がなく、R の後に足した(R-04): 試験だけの継ぎ目 `State::fail_fence_waits` が、作った待ちを捨てて EMFILE にし、`a_commit_whose_fence_wait_cannot_be_made_is_never_applied_and_its_client_is_cut` が、その commit が当たらない(別のクライアントの窓がキーボードを持ったまま)ことと、クライアントが切られることを確かめる。ADR-015 の追記の 4。
- **B4-02**(`app::lock`、`app::input`): unlock は、保留を流した後、`LockState::unlock` の前に、seat が押しているキーを普通の release の道で上げる(`input::release_keys`。`reset_keyboard` に空の held。B4-UD1 の (a))。lock の surface がその release を受け、desktop の `enter` の keys と修飾子は空。後で来る本物の release は何もしない。VK が押しているキーは上げない。波 1 の作業者の案(`w1b-input-B4-02.patch`)を当て直した。試験: `a_key_held_at_the_unlock_goes_up_on_the_lock_surface_and_not_to_the_desktop`。ADR-017 の追記の 5。
- **B5-02(続き)**: kokectl の遅い試験 `a_kokewm_that_takes_no_connections_exits_3`(待ち行列が満杯の listener で、10 秒の期限の後に終了コード 3)を入れた(波 1 の作業者の案)。
- 文書: `docs/architecture.md`、ADR-002 と ADR-007 の drm-ffi と patch 5 の追記(作業者が書いた)、ADR-013、ADR-015、ADR-017、ADR-018、ADR-019、ADR-020 の追記「M2 の Codex の見直し(2026-10-08)」(ADR-013 と ADR-018 は新しい節)、`docs/adr/README.md`、`docs/design/m2-plan.md` の 15.14、`docs/design/m3-plan.md`(1.4、5 章の Z1、Z7、Z11、Z16、R2b、R4b、H1、H4、7.1、9 章、11 章)、`third_party/drm-ffi/README.md`、`third_party/smithay/README.md`、`README.md`。

### 11.3 門

- 門は、全部の単位(波 2b と、B2-03、B4-02、任意の分を含む)を統合した後の木で回した。
- `scripts/check.sh`: 緑(`target/codex-fix/w2-integrate-check.log`。試験 2695 本、失敗 0。写した drm-ffi の 25 本と、その `kokewm.patch` の逆当てを含む)。
- `scripts/check-cs.sh`: 緑(`w2-check-cs.log`)。C#、`proto`、ホストのファイルは変えていないが、`check-gpu.sh` の前に回した。
- `scripts/check-gpu.sh`: 緑(`w2-check-gpu.log`。GPU と core の試験 2348 本(飛ばし 12)と e2e 305 本(飛ばし 4))。前後の `desktop-fingerprint.sh` は同じ(`w2-fp-before.txt`、`w2-fp-after.txt`、`w2-fp-compare.txt`: unchanged)。
- TTY の回帰: B3-01(drm-ffi)は、セッションの始めのコネクタの読み(kokewm-core の `card.rs` と `kms.rs`、Smithay の KMS の道の GETCONNECTOR、GETPROPERTIES など)に触れる critical の直しなので、6 章の 3 により、マージの前に短い TTY のセッション(起動、VT の往復、終了。10–15 分)をする(14 章)。B6-01 と B8-01 はセッションの始めと終わり、VT、KMS の commit、libinput に触れないので S7a で見る。B7-02、B7-03(hotplug と DPMS)、B5-07(子の fd)、B10-X1(環境の戻し)は minor で、S7a で見る(m3-plan 7.1)。
- 計測: 計測した道(shm の写し、4K のフレーム)を変えた直しはない(B8-03 は encode の push に検査を 1 つ足すだけ)。

### 11.4 波 2 の後に残るもの

- B9-UD1 の (a) のうち、`IPolicy.cs` の `Decide` と `TakeCommands` の doc、failover の module doc の 1 文、今の意味を固める試験(`commands_sent_ahead_of_a_late_answer_still_apply`。仕分けの B9-U1 の案)は、波 2 の時点ではまだ入れていなかった(ADR-018 の追記には書いた)。マージの前に入れた(14 章の 3)。
- B3-01: upstream への報告はマージの後にユーザーが決める((2026-12-10)報告しない(基本的には): ADR-002 の追記「upstream へは出さない」、judgment-log 150 章の J-12538、J-12559)(報告の下書きは `target/codex-fix/drm-ffi-upstream-report.md`)。Miri は入れないと決めた(10.1 の 1)。
- B7-02: 電源を切ったシリアルのあるモニタを動いている間に別のコネクタへ挿し替えると、新しいコネクタでは点く(B7-UD1 の (b)。ADR-019 の追記)。挿し替えが速いと、新しい head が来てから古い head が去るまでの約 2.5 秒は profile の値になる。同じシリアルの双子とセッションの層はコネクタごと。
- B7-03: マスターを失った装置と pause の装置での切りの断りは activation に任せる(意図した振る舞い)。電源の食い違いをプロトコルのクライアントに見せる所は M6 までない。
- B5-07: fd の上限より上の fd は WARN で開いたまま。起動の直前に別のスレッドが CLOEXEC なしで開いた fd は子に届きうる(kokeWM のスレッドはそうしない)。
- B5-10: 判定から unlink までの短い窓は、どの X サーバの引き継ぎにもあり残る(決め手は抽象の名前)。
- B5-06 の部分 3(IPC のソケットの隣のロックのファイル)は記録だけ。
- B6-05: Smithay の `initial_decoration_configure_sent` が装飾の破棄で戻らない件は、R-02 で直した(patch 5 の破棄で印も戻す。試験 `a_decoration_made_again_before_the_first_buffer_is_configured`。`third_party/smithay/README.md`)。blocker に止められていた commit が破棄の後に当たると、装飾はその commit から外れる(1 つ早い。見た目だけ)。
- B10-04: 起動の待ちの間の Ctrl+C は、遅くとも期限(5 秒)で効く。
- B6-03 の残りと B9-01: C# の `Workspaces` が Allow の前に送る命令(付随の命令)は、答えが遅れても、kokeWM が打鍵で止めても当たる(ADR-018 の追記。形は Z7)。

## 12. R と直しの波 3(2026-10-08)

### 12.1 R の記録

- 範囲: 9e9a2dc..47ca2f8(波 1 の e1b4cb6 と波 2 の 47ca2f8)。HEAD は 47ca2f8(R を出す 1 分前にコミットした)。依頼は 5 章の R の観点に、drm-ffi の `kokewm.patch` と README と patch が足した試験(`src/tests.rs`、`src/fake_kernel.rs`)、Smithay の patch 5 を足したもの(写しの元のファイルは読まない)。依頼の写しは `target/codex-review/R.sh`、答えは `R.md`、経過は `R.err`。
- 回した: 14:37–14:42(JST)。tokens 363,375、終了コード 0。`.err` に上限の文はない(「usage limit」の 3 行は、Codex が読んだこの記録と B1 の仕分けの文の引用)。Codex が回したのは読むだけのコマンド(git、rg、sed、ls)だけで、ほかのエージェントは起こしていない。
- 依頼に B2 の `core/app/explicit_sync.rs`(13 章で「R で一言問う」とした)を書き忘れ、Codex もそのファイルを開いていない(13 章、14 章)。
- 指摘: 4 件(critical 0、major 2、minor 2)。重さは Codex の値のまま(R は 4 件なので、仕分けの別の記録は作らず、この節を記録にする。R-02 と R-04 は直しの作業者が直す前の赤を見た)。
- 問題を認めなかった所(Codex): B1-01 の改めと B2-03 の組み合わせ(`import_awaited_dmabuf` はクライアントの surface だけ、描画先と `copy_to_host` は待つ、待ちの作成と登録の失敗はどちらも commit を当てない)、B5-01 の予算と `Reregister`、B4-01 / B4-02 / B8-01 の lock の始めと終わりの順、B6-01 の並べ替えの順、drm-ffi の 10 の包み(カーネルが返した数を受け皿の capacity と比べてから `set_len`。8 回の後の `EAGAIN` は、起動では明示の失敗、hotplug では WARN と次の scan で、起動と hotplug の読みを壊さない)、Smithay の patch 5 の順(object を `take` し、mutex を放してから callback)、B10-03 の `end_helper`(待っていない子は zombie で PID を持つので、確かめてから signal までに再利用されない)。
- 赤の試験: 「直す前に赤を見た」とした試験は、直した分岐を概ね直接通す(Codex)。例外は 2 つ: B2-03 は登録の失敗の側だけ(R-04)。B3-01 の 2 つの試験は直す前も普通の `cargo test` では緑で、「Miri なら赤」は回していない推定(`third_party/drm-ffi/README.md` と試験の注はそう書いている。Miri は入れないと決めた。10.1 の 1)。
- 取り下げと回したもの: Codex はどれも妥当とした(B1-07 の後半、B3-04、B3-08、B9-04、B10-01 の取り下げ。B6-06 → Z1、B3-05 → Z16、B3-06 と B7-01 → Z2、B5-03 と B5-04 → H4、B6-04 → R4b、B10-10 と B10-13 → R2b)。B2-02 → Z1 だけは、技術の上の安全でなく運用の上の例外とした(R-01)。

### 12.2 指摘と扱い

| ID | 元の指摘 | 要点 | 重さ | 確かさ | 扱い |
|---|---|---|---|---|---|
| R-01 | B2-02 | (既知)同期 subsurface のまだ当てていない commit を置き換えると、`DrmSyncobjCachedState::merge_into` が前の release point をすぐ signal する。バッファごとに同じ timeline を使うクライアントでは、表示中のバッファの前の点も済みになり、GPU が読んでいる間にクライアントがそのバッファを書き直せる | major | 確か | Z1 で直すまま(マージの条件 2 の例外。5 章)。Codex の判断: 延期は「main が Z1 まで explicit sync のクライアントに使われない」間だけ受け入れられる。この条件を 5 章、ADR-015 の追記の 3、m3-plan の Z1 に書いた。**Z1 で直した**(2026-10-09、`m3`。Smithay の patch 6)。条件は終わった |
| R-02 | B6-05 の近く | Smithay の `initial_decoration_configure_sent` が装飾の object の破棄で戻らない。最初の configure の後、最初の buffer の前に装飾を壊して作り直し、交渉の形が前と同じなら、新しい object に configure が届かず、v1 を守るクライアントは buffer を付けずに待ち続ける(波 2 の後は 11.4 に記録だけしていた) | major | 確か | 波 3 で直した: patch 5 を広げ、破棄で印も戻す(12.3) |
| R-03 | B10-05 | スクリプトの後片付けは、ログの数の PGID を `pgrep -s 0 -g` で確かめて signal する。同じセッションの中で PID が一巡して、別のプロセスが同じ PGID を取ると、無関係な group に TERM と KILL を送る(`-s 0` は別のセッションの再利用だけを閉じる) | minor | 機構は確か。起きるのはごくまれ | M3-0 の Z12 に回す: クライアントの group の後片付けを、スクリプトの数の PGID から、Rust の側が持つ pidfd か cgroup(`cgroup.kill`)へ移す。赤の試験の案(同じ数の PID / PGID の別のものを登録した偽の reaper に TERM / KILL が届かない)を Z12 の条件にした(m3-plan 5 章)。architecture.md の `tty-run.sh` の後片付けにも残る窓を書いた。**Z12 で直した**(2026-10-09、`m3` の波 1b): `kokewm --reap-leftovers`(child subreaper と pidfd)。ADR-020 の追記 M3-0 の Z12 |
| R-04 | B2-03 | fail-closed の 2 つの道のうち、待ちを作れない側(fd の dup、eventfd などの失敗。`Err` の腕)に試験がない。波 2 の赤の試験は登録の失敗の側だけを通す | minor | 確か(試験の穴) | 波 3 で直した: 試験だけの継ぎ目と試験(12.3) |

### 12.3 直しの波 3

本体の外の worktree(`target/wt-w3`。47ca2f8 から)で 1 人の作業者が直し、差分(`target/codex-fix/w3.patch`。11 ファイル)を本体に当てた。赤と変異のログは `target/codex-fix/w3-logs/`。

- **R-02**(Smithay の patch 5、`app::decoration`): `zxdg_toplevel_decoration_v1` の `Request::Destroy` で、`decoration_destroyed` を呼ぶ前に、toplevel の `XdgToplevelSurfaceData` の `initial_decoration_configure_sent` を false に戻す(`compositor::with_states`)。印は object があるときだけ立つので、object ごとに持つのと同じ。印の doc(`xdg/mod.rs`)も「toplevel の今の装飾の object について」と直した(patch の `xdg/mod.rs` の節に、項目 3 と項目 5 の hunk が 1 つずつ)。`kokewm.patch` は、きれいな 928d4a9 の写しとの `diff -u` で、前の順のまま作り直した(同じ作り方で 47ca2f8 の patch がバイトまで同じに出ることを確かめた。`w3-logs/regen-at-47ca2f8.patch`)。逆当ても、きれいな木への順当てが `third_party/smithay/src` と同じになることも見た(`w3-logs/smithay-patch-check.log`)。試験: `a_decoration_made_again_before_the_first_buffer_is_configured`(赤。直す前は configure が届かない)。文書: `third_party/smithay/README.md` の 5(「残した端」の段落を消し、試験は 8 つ)、ADR-002 の patch の 5、architecture.md の「装飾」。
  - ADR-002 の決定 3 と M2 の追記では、Smithay の patch はユーザーの決定で入れる。patch 5 そのものは 2026-10-08 の決定(B6-UD1 の (a))で入ったが、R-02 のための広げはその決定の文に名指されていない。同じ指摘(B6-05)の筋道を閉じる直しとして当て、マージのときにユーザーに確かめる(14 章)。
  - Smithay の上流への注(kokeWM の誤りではない): `has_pending_changes` はこの印を見ないので、`new_decoration` で `send_pending_configure` を呼ぶ合成器は、印を戻しても configure を逃しうる。kokeWM は `send_configure` を呼ぶので当たらない。
- **R-04**(`app::implicit_sync`、`app::mod`): `services.rs` の `fail_exit_watches` と同じ形の試験だけの継ぎ目を足した。`State` の `#[cfg(test)]` の欄 `fence_waits_to_fail` と設定の `State::fail_fence_waits(n)`、`block_until_readable` の中の `fence_wait_fault()` が、作れた待ち(`Ok(Some)`)を捨てて EMFILE の誤りにする(試験のビルドの外では何もしない)。試験: `a_commit_whose_fence_wait_cannot_be_made_is_never_applied_and_its_client_is_cut`(継ぎ目がない木ではビルドが通らない)。窓がキーボードを持つ 2 つ目のクライアントを証人にし、その commit が一度も当たらない(証人がキーボードを失わない)こと、待ちが作られないこと、クライアントが切られることを見る。`assert_disconnects` は 0 でなく `base.count(CLIENTS)` と比べるようにした。製品の 3 つの部分と継ぎ目を 1 つずつ外した写しで、試験は期待した所で落ちた(`w3-logs/r04-mutations-summary.txt`): 永久の blocker を外すと証人がキーボードを失い、切断を外すか fail-open に戻すとクライアントの数が 2 のまま、継ぎ目を外すと待ちの数が 1。acquire point の GPU の版は同じ継ぎ目を通るので足していない。文書: ADR-015 の追記の 4 の試験、8 章の B2-03 の行、11.2 の B2-03。
- 作業者の門(worktree、自分の `CARGO_TARGET_DIR`): `check.sh` が緑(試験 2697 本)、kokewm-core の explicit_sync、implicit_sync、decoration、deferred の GPU の試験 57 本が緑(`w3-logs/w3-gpu-targeted.log`)。

### 12.4 門

- `scripts/check.sh`: 緑(`target/codex-fix/w3-check.log`。試験 2697 本、失敗 0、飛ばし 8。写した drm-ffi の試験と、Smithay と drm-ffi の `kokewm.patch` の逆当てを含む)。
- `scripts/check-gpu.sh`: 緑(`target/codex-fix/w3-check-gpu.log`。GPU と core の試験 2350 本、e2e 305 本)。前後の `desktop-fingerprint.sh` は同じ(`w3-fp-before.txt`、`w3-fp-after.txt`、`w3-fp-compare.txt`: unchanged)。
- `scripts/check-cs.sh`: 回していない(C#、`proto`、ホストのファイルは変えていない)。
- TTY の回帰: 波 3 はセッションの始めと終わり、VT、KMS の commit、libinput に触れない(R-02 は xdg の装飾のプロトコル、R-04 は試験のビルドだけの継ぎ目)。6 章の 3 により S7a で見る。マージの前の短い TTY のセッション(B3-01)は 14 章のまま。
- 計測: 計測した道は変えていない。

### 12.5 R2(波 3 の差分の見直し)

5 章の R の規則(確かな critical / major が出たら、もう 1 波直してその差分だけを見せる)により、波 3 の差分(47ca2f8 の上の stage した差分。`git diff --cached`)を Codex にもう一度見せる(`target/codex-review/R2.sh`、`R2.md`、`R2.err`)。R2 は 2026-10-08 15:14–15:17(202,269 tokens、exit 0、上限の文なし)。新しい指摘はない(critical 0、major 0、minor 0)。R-02 の直し(mutex を放してから `with_states` で印を戻す。lock の逆順、再入、死んだ surface での panic はない)と R-04 の試験の継ぎ目(製品ビルドでは消える。`Err` の腕の永久の blocker と `no_memory` の切断を通る)は筋道を閉じている。これまでの束と R が読まなかった `core/app/explicit_sync.rs` も読み、acquire point の commit も同じ fail-closed の `block_until_readable` を通るので、B1-01 の改め(書き手を CPU で待った import)の前提は保たれる、とした。文書とコードの食い違いもない。これで R は閉じた。

### 12.6 R3(マージの前の差分の見直し)

マージの前に stage した差分(96b6baf の上。`tty-run.sh` の直し A と C とその試験 `tty_run_script/desktop.rs`、`sessions.rs`、`tty_run_script.rs`、B9-UD1 の (a) の残りの試験と、failover と `IPolicy.cs` の doc。文書は飛ばしてよいとした)を Codex に見せた(`target/codex-review/R3.sh`、`R3.md`、`R3.err`)。R3 は 2026-10-08 19:35–19:37(gpt-5.6-sol、91,052 tokens、exit 0、上限の文なし。読むだけで、何も動かしていない)。3 件(critical 0、major 2、minor 1)。どれも Codex の確かさは高く、直す側も赤の試験で筋道を確かめた。マージの前に、赤の試験から直した(赤は `target/premerge/r3-red.log`。直す前の木で 3 つの試験が落ちた)。

- **R3-01**(major。`scripts/tty-run.sh` の `find_desktop_vt` と `precheck_desktop_vt`): `find_desktop_vt` は候補の VT が 1 つかだけを見ていたので、ユーザーの生きた `Class=user` の Wayland のセッションが同じ VT に 2 つあれば(セッションの替わり目で古いものがまだ online のときなど)その VT を返し、`precheck_desktop_vt` も `yours` が 1 つ以上なら通した。「ユーザーの 1 つの生きた Wayland のセッション」という説明にも、デスクトップの VT にほかの生きたセッションがないという安全の条件にも合わない。
  - 直し: `find_desktop_vt` は候補のセッションを数え、ちょうど 1 つのときだけその VT を返す(0 か 2 つ以上なら、同じ VT の上でも status 1)。`precheck_desktop_vt` は `yours` がちょうど 1 つで `others` が 0 のときだけ ok(文は変えない。2 つなら「yours: 14 15」と両方を名指す)。
  - 試験(赤): `the_desktops_vt_is_that_of_the_users_live_wayland_session` に VT 4 の 2 つのセッション(14 が online、15 が active。`TWO_ON_VT_4`)で status 1(直す前は「4」)。`the_pre_checks_refuse_a_desktop_vt_that_another_live_session_holds` に、`TTY_RUN_DESKTOP_VT=4` の本番の事前の検査がその 2 つで「FAIL … (yours: 14 15)」(直す前は ok)。
- **R3-02**(major。`scripts/tty-run.sh` の `desktop_log`): grep が行のどこでも部分一致したので、Wayfire のほかのソースのログの私的な文(窓の題など)に `types/output`、`output-layout`、`libseat` などがあれば `desktop.log` に写った。`desktop.log` は証拠として残し、見せうる。
  - 直し: 行は出どころで選び、メッセージの文では選ばない。grep の正規表現はジャーナルの行の頭(`[単調時刻] ホスト `)に錨を置き、logind の行はジャーナルの識別子の欄(`systemd-logind[PID]: `)で、Wayfire の行は識別子の後の、重さと時刻のすぐ後のソースの位置の欄(`II 2026-10-08 17:15:08.038 - [path:line]`、libseat は `[libseat] [libseat/backend/logind.c:355]`)の中に `backend/drm`、`backend/session`、`libseat`、`output-layout`、`types/output`、`wayfire/src/(core/)?output` があるときだけ残す。journalctl が字下げする、複数行のメッセージの続きの行は頭の形に合わないので落ちる。Codex の案の正規表現(パスの頭に錨を置き `(\/|:|\])` で終える)は、実際の `[wayfire/src/core/output-layout.cpp:941]` に合わない(`output` の後が `-`)ので、欄の中の部分一致にした(欄はコンパイルのときの `__FILE__` で、利用者の文は入らない)。awk の縮め方は変えていない。
  - 確かめ: 10-08 と 10-07 の s6-vt-auto の `desktop.log`(149 行と 1600 行。行の形は `II|EE 日付 時刻 - [backend/drm/…]`、`[wayfire/src/core/output-layout.cpp:…]`、`[libseat] [libseat/backend/logind.c:355]`、logind の `systemd-logind[1044]:`)と、`target/tty-runs/` のすべての `desktop.log`(4,658 行。前の grep が残したもの)の全行が、新しい選び方でも残る。10-08 の `desktop.log` を偽の `journalctl` で `desktop_log` に通すと 149 行がそのまま出る。
  - 試験(赤): `the_desktop_log_keeps_the_output_lines_and_caps_each_message` の私的な行を `[wayfire/src/view/view.cpp:1] a private window title: notes about systemd-logind, types/output and libseat` にし、字下げした 2 行目(`II … - [backend/drm/drm.c:1] the private notes' second line`)を足した。直す前は 2 行とも残った。本物の `[types/output/swapchain.c:109]`、`[backend/drm/atomic.c:82]`、`[wayfire/src/core/output-layout.cpp:941]`、`[libseat] [libseat/…]`、logind の行は残る。
- **R3-03**(minor。`policy/Koke.Policy.Sdk/IPolicy.cs`): `TakeCommands` の doc が「答えがどうなっても当たる」と無条件に読めたが、ユーザーが Mod+Ctrl+Shift+P で FloatingPolicy に退避している間は、`Failover::primary_decided` が primary の決定をすべて捨てる(failover の module doc の「meanwhile … what it sends is dropped」と ADR-018 の決定 3 のとおり)。
  - 直し: `TakeCommands` の doc は、遅れた答えと打鍵の規則のときに当たると書き、例外として「退避の間は、ホストが送るものをこの命令も含めてすべて捨てる」を足した。`Decide` の doc にも同じ一文(答えも命令も)。SPDX の頭はそのまま。architecture.md の `IPolicy` と、ADR-018 の Codex の見直しの追記の 3 にも同じ例外を書いた。doc だけなので新しい試験はない(Codex も必須でないとした。近い道は `a_policy_handed_over_is_as_away_until_handed_back` が通る)。

文書: architecture.md の `tty-run.sh` の前の検査と `desktop.log` の項、証拠の README(`docs/research/evidence/m2-premerge/`)の A と C、14 章の 3 と 4。

門(本体、マージの前の文書と R3 の直しを当てた木):
- `bash -n scripts/*.sh` と `shellcheck -x -S warning scripts/*.sh` が通る。
- `tty_run_script` の試験 39 本が緑(`target/premerge/r3-green-tty.log`)。e2e の crate の試験を `check.sh` と同じに(`--skip ::nested_ --skip ::fixture_`)回して 242 本が緑、飛ばし 1(`r3-e2e.log`)。
- `check.sh` が緑(試験 2702 本、失敗 0、飛ばし 8。前の 2702 と同じ。足したのは今ある試験の中の検査だけ。`r3-check.log`)。
- `check-cs.sh` が緑(生成物は protoc と同じ、ビルドの警告 0、C# の試験 143 本、C# のホストを使う Rust の試験 4 本。`r3-check-cs.log`)。

R3 の直しの差分は、5 章の規則(確かな major の直しの差分をもう一度見せる)どおり、R4 で Codex に見せた(12.7)。

### 12.7 R4(R3 の直しの見直し)

R3 の直しの差分だけを Codex に見せた(`target/codex-review/R4.sh`、`R4.md`、`R4.err`)。見せた差分 `target/codex-review/R4-fix.diff` は、R3 で見せた stage の状態(96b6baf に `target/premerge/harness.patch` と `b9-rest.patch` を当てたもの)から今の stage への、コードのファイルだけの差分(`scripts/tty-run.sh` の `find_desktop_vt`、`precheck_desktop_vt`、`desktop_log`、`tty_run_script/desktop.rs`、`policy/Koke.Policy.Sdk/IPolicy.cs`)。問いは、R3-01–03 のそれぞれが閉じたか、`desktop_log` のソースの位置の欄での選び方がまだ私的な文を残しうるか、逆に要る行を落としうるか(`target/tty-runs/20261008-171430-s6-vt-auto/desktop.log` の本物の行の形と照らす)、直した所のコメントと doc がコードと合うか。R4 は 2026-10-08 19:48–19:50(gpt-5.6-sol、88,917 tokens、exit 0、上限の文なし。読むだけで、何も動かしていない。index と作業木は変わっていない)。新しい指摘は 1 件(major 1)。

- R3 の 3 件(Codex の判断):
  - R3-01: 一部。同じ VT の 2 つのセッションの筋道は閉じ、足した 2 つの試験は直す前の木で赤になる。ただし R4-01。
  - R3-02: 閉じた。選び方はジャーナルの行の頭、識別子、重さと時刻のすぐ後のソースの欄に限られ、文と字下げの続きの行には合わない。足した試験は前の grep では私的な 2 行が残るので赤。本物の 149 行と、空でない 11 個の `desktop.log` の 4,658 行は、新しい正規表現ですべて残る。
  - R3-03: 閉じた。`Decide` と `TakeCommands` の例外は、`Failover::primary_decided`(poll した答えと命令をまとめて捨てる)と module doc に合う。doc だけなので新しい試験は要らない。
- **R4-01**(Codex は major、確かさ高。`scripts/tty-run.sh:617` の `find_desktop_vt`、試験は `desktop.rs:124` の近く): `find_desktop_vt` は VT が正の整数かを見てからセッションを数えるので、ユーザーの生きた `Class=user` の Wayland のセッションが 2 つあり、片方の `VTNr` が空(`live_sessions` が 0 にする)なら、それを数えずにもう片方の VT を返す(`14 me user wayland online 4` と `15 me user wayland active 0` で「4」)。「ちょうど 1 つのときだけ」というコメントと要求に合わず、`precheck_desktop_vt 4` も VT 0 のセッションを見ないので通る。
  - Codex の直し方: 数える条件(uid、class、type)と、その 1 つが正の VT を持つ条件を分ける(数えてから `[[ $vt =~ ^[1-9][0-9]*$ ]] && found=$vt`、終わりに `((sessions == 1)) && [[ -n $found ]] || return 1`)。赤の試験の案: 上の 2 行の表で `find` が「status 1」(今の木では「4」と status 0)。
  - 確かめ(Claude、2026-10-08): 筋道は閉じる(確か)。stage した `live_sessions` と `find_desktop_vt` を切り出し、上の 2 つのセッションを返す偽の `loginctl` で回すと「4」と status 0 だった(試験は書いていない)。重さについての読み: VT を持たないセッション(seat のない遠隔のセッションや、VT のない seat のもの)は VT の切り替えでは映らないので、往復の先の VT に何が映るかという事前の検査の安全の条件は崩れない。害はコメントと要求の言葉との食い違いと、曖昧な状態を止めないことで、4 章の重さでは minor とも読める。Codex の案で直す(1 ファイルの小さな直し。そういうセッションがあると、`TTY_RUN_DESKTOP_VT` なしの実行は止まる)か、コメントを「VT を持つ生きた Wayland のセッション」に直すか、重さをどうするかは、まだ決めていない(14 章の 5)。
- `desktop_log` の境界(Codex): 新しい指摘はない。
  - 欄の中の部分一致は、将来の別のソースのパスがたまたま対象の文字列を含めば余計に残しうるが、利用者の文が合う範囲に入ることはない。
  - 識別子の `[^:]+` は広いが、すぐ後に `: [A-Z]{2} 日時 - 欄` を要るので文まで走らない(本物の `/usr/lib/gdm-wayland-session[PID]:` のために要る広さ)。`_COMM=wayfire` で識別子が wayfire でない行は、そのために意図どおり残る。
  - 識別子に `:`、ホスト名に空白、大文字 2 文字でない重さ、`[libseat]` のほかの前置きがある行は落ちるが、本物のログにはそういう形はない。
  - 欄の中の `:` や `[` はかまわず、欄は最初の `]` で終わり、その後の文の `[`、`]`、`:` は選び方に効かない。字下げの続きの行は落ちる。logind はジャーナルの頭のすぐ後に `systemd-logind[数字]: ` がある行だけ。
- コメントと doc は、R4-01 の一点のほかはコードと合う(Codex)。


**R4-01 の直し**(2026-10-08): `find_desktop_vt` は、class が user で type が wayland のユーザーの生きたセッションを VT の有無にかかわらず数え、ちょうど 1 つでその VT が正の整数のときだけ返す。`precheck_desktop_vt` は、その VT の外(ほかの VT か VT なし)にあるユーザーの生きた Wayland のセッションを `your other Wayland sessions` として挙げ、それがあれば FAIL にする。赤の試験(直す前に赤を見た): `tty_run_script::desktop` の表 `ONE_WITHOUT_VT`(14 が VT 4、15 が VT 0)で find が status 1、`TTY_RUN_DESKTOP_VT=4` の実行の前の検査が `(yours: 14; your other Wayland sessions: 15)` で FAIL。前からの 2 つの期待の文も新しい挙げ方に合わせた。`tty_run_script` の試験 39 本が緑、bash -n と shellcheck も通る。


**R5**(2026-10-08 19:53–19:54、`target/codex-review/R5.sh`、`R5.md`、`R5.err`。読むだけ。exit 0): R4-01 の直しだけを見せた。答えは「指摘なし」: R4-01 は閉じ、追加した 2 つの試験は直す前に赤、`set -u`、空と複数の配列、0 件と複数のセッション、メッセージの組み立てにも新しい誤りはない。これで R から R5 までの見直しは閉じた。
## 13. 残り(読まれなかったもの)

- どの束も、対象の製品のファイルで読まなかったと明かされたものはない。続きの束は要らない。
- 部分的にしか読まれていないもの(Codex の言葉の要約。詳細は各束の記録の 8.3):
  - B2: `core/app/gpu_tests.rs`(752 行)、`core/vk_smithay/gpu_tests.rs`(1357 行)。`core/app/explicit_sync.rs`(342 行)は読んだものに名が挙がっていない(R で一言問うとしたが、R の依頼に書き忘れ、R でも開かれていない。12.1)。
  - B4: testkit のクライアントと host_input、e2e の `nested_ime.rs`、`im_wire.rs`、`nested_input.rs` などは、関係する道だけ。
  - B6: testkit の 5 ファイル(1,003 行)と e2e の 4 ファイル(705 行)は索引だけ。
  - B7: GPU の試験 5 ファイル(2,865 行)と e2e と `tty_report` の 8 ファイル(2,477 行)は関係する試験だけ。testkit の 3 ファイル(508 行)は読んだかが書かれていない。
  - B8: 大きな報告を作る部分と、試験の診断の補助。B1、B9: 生成物と、境界に関係しない試験の本文。
  - B3 と B5 は束の外のファイル(B7、B4、B9 の対象)を、確かめ役が必要な所だけ読んで補った。
- 試験の基盤の参照だけの 100 ファイル(38,311 行。1 章)。
- 確かめ役が Codex の評価のまま確かめ直していない「欠陥なし」の所(各束の記録の 8.1)。
- 波 2 の写しの木(`third_party/drm-ffi`)と Smithay の patch 5 は、Codex の束の範囲(9e9a2dc まで)の外だったので、R で見せた(`kokewm.patch`、README、patch が足した試験。写しの元のファイルは読ませていない)。R は drm-ffi に問題を認めず、patch 5 の近くに R-02 を見つけた(12 章)。
- マージの条件(5 章の 1)で、この残りと 11.4、12 章をユーザーに見せる。

## 14. 次

1. R2(12.5)の答えを 4 章で仕分ける。確かな critical / major が出たら、もう 1 波直してその差分だけを見せる。
   - 【済み 2026-10-08】R2 は新しい指摘なし(critical 0、major 0、minor 0)。R は閉じた(12.5)。
2. 波 3 のコミット: 直前にユーザーに gpg-agent を準備してもらい、`m2` に。題は `M2 Codex fixes wave 3: ...`。
   - 【済み 2026-10-08】96b6baf。
3. 11.4 の B9-UD1 の (a) の残り(C# の doc に触れるので `check-cs.sh` も)を入れる。ADR-018 の確定の前に。
   - 【済み 2026-10-08】マージの前の文書のコミットで入れた。
     - 試験 `app::policy::tests::commands_sent_ahead_of_a_late_answer_still_apply`(B6-03 の activation の試験の後): A と B を map し、A がフォーカスを持つ。ホストが `SetVisible{B,false}` で B を隠した後、B が A の token で activate する。期限(`advance(100)`)で FloatingPolicy の Allow が B を見せてフォーカスを移す。その後にホストが付随の命令 `Commands[SetVisible{A,false}, SetVisible{B,true}, Raise{B}, Focus{B}]` と遅れた `Answer{Allow(true)}` を送ると、答えは捨てられ、命令は当たる(A が隠れ、B が見えてフォーカスを持ち、activation の結果は FloatingPolicy の 1 つだけ)。直す前の木でも緑(今の意味を固める試験)。作業者が写しで `Failover` を「期限を過ぎた後の primary の `Commands` を捨てる」に変えると、この試験だけが落ち、ほかの `app::policy::tests` は通ったままだった(この意味を見る試験はほかになかった。変異の差分は git の外の `target/premerge/b9-rest-mutation.diff`)。
     - doc: failover の module doc に「primary が答えの直前に送った命令(C# のホストの `TakeCommands`)は primary 自身のもので、答えが遅れても来たとおりに当たる(ADR-018)」の一文。`policy/Koke.Policy.Sdk/IPolicy.cs` の `Decide`(一緒に決めた命令は答えが捨てられても当たる)と `TakeCommands`(答えが遅れて捨てられても、打鍵の規則が activation を止めても当たる。kokeWM が行わなかった activation のために workspace を切り替え、フォーカスを動かしうる)。
     - ADR-018 の Codex の見直しの追記の 3 と、M2 の完了の照合の追記の 2 を、入れたことに合わせて直した。
     - 【R3 で改めた】R3-03: `Decide` と `TakeCommands` の doc に、手での退避(Mod+Ctrl+Shift+P)の間はホストが送るものを付随の命令も含めてすべて捨てる、という例外を足した(12.6)。
     - 門(本体、マージの前の文書を当てた木): `check.sh` が緑(試験 2698 本、失敗 0、飛ばし 8。波 3 の 2697 に新しい試験 1 本)、`check-cs.sh` が緑(C# の試験 143 本、C# のホストを使う Rust の試験 4 本。生成物は protoc と同じ)。
4. マージの前の短い TTY のセッション(B3-01。6 章の 3。起動、VT の往復、終了。10–15 分。時間はユーザーと決める)。
   - 【済み 2026-10-08】17:14–17:44 JST、96b6baf の session のビルドで `scripts/tty-run.sh s5a-check s6-vt-auto s6-dpms`。記録は `docs/research/evidence/m2-premerge/`。
     - s5a-check: 終了コード 0。写した drm-ffi のコネクタの読みで、3 枚のモニタとも名前と EDID の識別が出た(B3-01 の直しの後の、起動のコネクタの読み)。
     - s6-vt-auto: 終了コード 0。kokeWM の側の VT の往復 10 回(往復の先は Wayfire でなくテキストの VT2 だった。下)、`census after resume changes=[]` が 10 回、取りこぼし DP-2 6 / 31336(5 はクライアントの commit が遅れた)。
     - s6-dpms: kokectl の電源の命令 40 個がどれも 0 で終わり、head の切り 40、入れ 40、HDR の色の戻し(`color restore ok`)、`census=ok`。ただし終了コード 124: `done` の後にユーザーが終了のバインドを押さず(ユーザーがチャットで確かめた。バインドの 1 回目の INFO もない)、1200 秒の上限の TERM で終わった。`tty-run.sh` の規則ではこの実行は数えないが、DPMS の部分は終わっていた。
     - **Wayfire の側の失敗**(原因が分かった。kokeWM の回帰ではない。証拠の README の「Wayfire への引き継ぎ」): s6-vt-auto の 1 回目の往復の間に、Wayfire の 3 つの出力の commit がすべて「Atomic commit failed: Invalid argument」で断られ、swapchain の試しの失敗を出し続けて戻らなかった(セッションの後に Wayfire はクライアントと一緒にコアダンプの信号で終わり、ユーザーはログインし直した)。2026-10-08 に、ジャーナルと logind のセッションのファイル(どちらも読むだけ)、wlroots 0.20.2 とカーネルのソース、wlroots の履歴で調べた:
       - 原因 1(wlroots): Wayfire の wlroots 0.20.2 は、pause で出力を壊すときの CRTC を切る commit が session の inactive で断られると、コネクタの CRTC の記録を残し、resume でカーネルの今の割り当てを読み直さない(upstream の 0f255b46「backend/drm: Remove automatic reset on VT switch」が 0.19 で resume の reset を消した回帰)。Wayfire はこの日の DPMS と hotplug で自分の割り当てを DP-2 269、HDMI-A-2 387、DP-4 151 に変えていた(17:13:59 にユーザーが tty3 へ移ったときの「Failed to disable CRTC」の行。10-07 の pause はどれも 151/269/387)。tty3 の fbcon が DP-2 151、HDMI-A-2 269、DP-4 387 に戻し、kokeWM はそれを読んで保った(起動の `current_crtc`)。3 つの巡回なので、Wayfire の 1 コネクタずつの commit はどれも EINVAL になる。10-07 は割り当てがたまたま同じだった。kokeWM なしの Wayfire → テキストの VT → Wayfire でも同じになる(推論。試していない)。
       - 原因 2(ハーネス): `tty-run.sh` の `find_desktop_vt` が logind の `State` を見ず、closing のまま残ったセッション 1(VT2)を取った。VT2 は今はテキストのログイン(セッション 13)で、10 回の引き継ぎはどれもテキストのコンソールへ行った(切り替えごとの 167–185 ms の止まりは fbcon の復元)。「9.4 秒の遅れ」は、ユーザーが手で Wayfire の VT(VT4 と推定)に移るまでの時間で、Wayfire はそこで戻ろうとして原因 1 で壊れた。
       - kokeWM の側: pause と resume は 10-07 と同じ形(止まっている間は probe しないコネクタの読みだけで KMS を書かず、割り当てと mode も同じ)。s6-vt-auto は Wayfire への引き継ぎの証拠にはならないが、kokeWM の pause と resume の 10 回と `census after resume changes=[]` の証拠(B3-01、B3-07)としてはそのまま使える。
       - 扱い(この調べの後の段取り。マージそのものはユーザーの承認による):
         - A(マージの前): `find_desktop_vt` は `State` が online か active で `Class=user` のセッションだけを取る。デスクトップの VT にほかの生きたセッション(テキストのログインなど)があれば、事前の検査で FAIL にする。
           - 【済み 2026-10-08】マージの前の文書のコミットで入れた。`live_sessions` が logind の online か active のセッションを挙げ(`loginctl show-session -p Class -p Type -p VTNr -p State` を鍵で読む)、`find_desktop_vt` はユーザーの生きた `Class=user` の Wayland のセッションの VT を返す(そういうセッションが 2 つの VT にあれば分からないとして止まる。前は最初の 1 つを取った)。新しい事前の検査 `precheck_desktop_vt`「デスクトップの VT にユーザーの生きた Wayland のセッションがあり、ほかの生きたセッションがない」は、ほかのセッションを名指して FAIL にする。`TTY_RUN_DESKTOP_VT` を与えた本番の実行も logind に聞き、与えた dry run は聞かずに「(run)」の行を出す。「Ctrl+Alt+F2 returns to the desktop」の文はデスクトップの VT に。
           - 試験(`crates/kokewm/tests/e2e/tty_run_script/desktop.rs`。偽の `loginctl` と `journalctl` を PATH の先に置く): `the_desktops_vt_is_that_of_the_users_live_wayland_session`(10-08 のセッション 1、13、14 で、直す前は 2 で赤、今は 4)、`the_pre_checks_refuse_a_desktop_vt_that_another_live_session_holds`(`TTY_RUN_DESKTOP_VT=2` はセッション 13 を名指して FAIL)、`a_round_trip_goes_to_the_live_desktops_vt`(dry run が kokewm に `--tty-vt-roundtrip 4:20s` を渡す)。`sessions.rs` の source した `precheck` の 2 つの試験は、本物の logind に届かないよう `loginctl` を空の関数に置いた。
           - 実機の dry run(2026-10-08。`/run/systemd/sessions` を読むだけの `loginctl` の代わりを PATH の先に置き、logind には聞いていない): `scripts/tty-run.sh --dry-run s6-vt-auto` が「the desktop's VT is known (VT 4, …)」と「the desktop's VT 4 holds your live Wayland session and no other live session (yours: 20)」を出し、kokewm に `--tty-vt-roundtrip 4:20s:10` を渡す。
           - 【R3 で改めた】R3-01: `find_desktop_vt` はユーザーの生きた Wayland のセッションがちょうど 1 つのときだけ VT を返し(同じ VT の 2 つも分からないとする)、事前の検査は `yours` がちょうど 1 つで `others` が 0 のときだけ ok(12.6)。
         - C(マージの前): `desktop.log` に Wayfire の出力の行を足し、同じ行の繰り返しを最初の 20 行と数の行に縮める(今回の `desktop.log` は 149 行で、swapchain の試しの失敗と adaptive sync の行が落ちていた)。
           - 【済み 2026-10-08】マージの前の文書のコミットで入れた。取り出しは関数 `desktop_log` で、grep に `types/output` と `wayfire/src/(core/)?output` を足した(ジャーナルでは、swapchain の行は wlroots の `types/output/swapchain.c`、「Failed to configure primary output swapchain」は `wayfire/src/output/render-manager.cpp` から出る。adaptive sync の行の `core/output-layout.cpp` は前から残っていた)。awk が、同じメッセージ(時刻を除いて同じ行)を最初の 20 行(`DESKTOP_LOG_REPEATS`)だけ残し、終わりにそれを超えたメッセージごとに数と最後の行を 1 行(`-- capped: N lines of this message, …`)で書く。10-08 の 17:14:30 からのジャーナルでは、約 100 万行が 604 行になった(約 7 秒。縮めた 2 つのメッセージは 497,760 行と 497,755 行)。試験: `the_desktop_log_keeps_the_output_lines_and_caps_each_message`(journalctl の引数、私的な行が落ちること、出力と adaptive sync の行、各メッセージの最初の 20 行と数の行)。journald 自身が rate limit で捨てた分(「Suppressed N messages」の行)は入らないので、数は少なめになる。
           - A と C の門(本体、マージの前の文書を当てた木): `check.sh` が緑(試験 2702 本、失敗 0、飛ばし 8。前の 2698 に desktop.rs の 4 本。`target/premerge/check2.log`)。A と C の差分は、その後 R3 で Codex に見せた(12.6)。
         - B(M3-0 の Z12。m3-plan 5 章): デスクトップとの往復のある実行(s6-vt-auto、s6-vt-bind、s5-desk、hdr-roundtrip)の前の門。デスクトップの最後の pause の「Failed to disable CRTC」の行と、kokeWM の起動の `current_crtc` を比べ、違えば FAIL にしてデスクトップのログインし直し(か起動し直し)を促す。kokeWM が終わった後のデスクトップへの戻りも fbcon を通るので、kokeWM の中では直せず、この門が守る。
           - 【済み 2026-10-09、M3-0 の Z12(`m3` の波 1b)】`tty-run.sh` の `desktop_routing_gate`。往復の実行に roundtrip、s5a-60hz、s5a-144hz も入れた。ADR-016 の追記 M3-0 の Z12。
         - D(任意。M3-0 でユーザーと決める): kokeWM が自分で始める VT の切り替えの前に、まだマスターのうちにすべてのコネクタを CRTC から外す 1 つの commit(ADR-016 決定 7 の追記になる)。切り替えが起きないときの戻し(activation と同じ reset と描き直し)が要る。kokeWM から wlroots 0.19 以降へ直に渡す引き継ぎだけに効き、テキストの VT、SysRq、logind の切り替えを通る道には効かない。
         - wlroots への報告: ユーザーが決める。((2026-12-10)報告しない(基本的には): judgment-log 150 章の J-12538、J-12559)草案は git の外の `target/premerge/wlroots-report-draft.md`(投稿していない)。
         - 実機の確かめ(任意。ユーザーが決める): A と C の後、Wayfire にログインし直してから、s5a-check と s6-vt-auto を 96b6baf で回す。往復ごとに、gdm の警告、Wayfire の「Enabling seat」が 0.09–0.14 秒、3 つの出力の「Modesetting with」、atomic commit の失敗 0、切り替えから Disable まで 5–35 ms を見て、最後にデスクトップに戻れることを確かめる。
5. マージ(5 章の条件。B2-02 は条件 2 の例外)。ユーザーの承認の後、`git merge --ff-only m2`。マージのときに ADR-017–020 と M2 の追記のステータスを確定し、後に回した M1a / M1b の ADR の照合と承認も一緒にする(6 章の 5)。ADR-002 と ADR-007 の drm-ffi の追記、ADR-013 と ADR-018 の Codex の見直しの追記も、そのときに照らす。あわせてユーザーに見せて確かめること:
   - R-01 の条件(main を Z1 まで explicit sync のクライアントに使わない。5 章)。
     - 【決定 2026-10-09】受け入れた(下の A11。ADR-015 の追記)。
     - 【2026-10-09、M3-0 の Z1】B2-02 を Smithay の patch 6 で直し(ブランチ `m3`)、条件は終わった(ADR-015 の追記 M3-0 の Z1 の 3)。
   - R-02 の patch 5 の広げ(破棄で `initial_decoration_configure_sent` も戻す)が、2026-10-08 の決定(B6-UD1 の (a))に入るか(ADR-002 の決定 3。12.3)。
     - 【決定 2026-10-09】入る(下の A3。ADR-002 の追記)。
   - `core/app/explicit_sync.rs` が束でも R でも読まれていないこと(13 章)。マージの前に Codex に見せるかを決める。(その後の R2 が全体を読み、新しい誤りはないとした。12.5)
   - Wayfire の件(4 の扱い): A と C が入ったこと、B を Z12 に、D を M3-0 の決めることに回すこと、wlroots へ報告するか。
   - R3 の 3 件をマージの前に直したこと(12.6)と、その差分を 5 章の規則どおり Codex にもう一度見せるか。
     - 【済み 2026-10-08】R4 で見せた(12.7)。R3-02 と R3-03 は閉じ、R3-01 は一部(R4-01)。
   - R4-01(12.7。Codex は major): `find_desktop_vt` が `VTNr` のない生きた Wayland のセッションを数えないこと。マージの前に Codex の案で赤の試験から直すか(直したらその差分をまた見せるか)、コメントを直すか、重さを minor にして回すか。
     - 【済み 2026-10-08】マージの前に赤の試験から直し、その差分を R5 で見せて閉じた(12.7)。
   - **ADR のステータスの確定とユーザーの決定**: 【済み 2026-10-09】ADR のステータスの案と、照合でユーザーに回したもの(案は git の外の `target/premerge/adr-status-proposal.md`)に、ユーザーが「全部すすめで」と答えた(推奨どおり)。
     - ステータス: `docs/adr/README.md` の一覧のとおり。ADR-004、008、014、015、017–020 を承認済みにし、M1a、M1b、M2 の草案と追記を確定した(各 ADR の照合の追記)。ADR-012 は M1a の追記の 1 を含めて確定。ADR-016 は一部置き換え済み(決定 3 → ADR-019、決定 8 の終了 → ADR-017。A9 の案 2)。ADR-009 は提案のまま(A5)。各 ADR のステータスの行の下の古くなった項目(CP5 で確定する、など)も直した。
     - A1(ADR-001): `crates/koke-gpu/src/format.rs` に wlroots の MIT の表記とタグ `GPL-3.0-or-later AND MIT` を入れた(マージの前の文書のコミット)。生成物 2 つ(`kokewm.policy.v1.rs`、`Policy.g.cs`)は M3-0 の Z10 の REUSE.toml で覆う。`docs/research/evidence/` のスパイクのコードは SPDX の検査の外。
     - A2(ADR-002): 決定 2(上げの周期と週次のカナリア)は M3-0 の Z1 で新しい ADR に置き換える(m3-plan の 3 の 2 と Z1)。
     - A3(ADR-002): R-02 の patch 5 の広げは B6-UD1 の (a) に入る。
     - A4(ADR-003): 終了の待ち(`Runtime::exit` の最大 10 秒、`EXIT_GPU_TIMEOUT`)とデバイスの破棄の待ちは、決定 4 のフレームの経路の規則の外として受け入れる。
     - A5(ADR-009): ステータスは提案のまま。決定 4 の関門(`app::tty::gpu_tests::brightness`)にカーソルを戻すのは M3-0 の Z17。
     - A6(ADR-012): 単純な変換 4 つは M3-0 の Z18 で `geom_bridge` の名前のある関数へ。自分の丸めや clamp を持つ領域の計算(`area_from`、`usable_area`)はその module に残し、型の変換だけ `geom_bridge` を通す。
     - A7(ADR-014、ADR-020): 補助のコマンド(`busctl`、`systemctl --user`、`dbus-update-activation-environment`)は M3-0 の Z19 で `app::launch` の `posix_spawn` へ。
     - A8(ADR-014): M1b の validation なしの計測は承認済みの逸脱 1 に入る。
     - A10(ADR-019、ADR-020): ADR-019 の Codex の追記の 1 と ADR-020 の Codex の追記の 2 は追記として受け入れる。ADR-020 の追記の 12(B5-03、B5-04)は、M3 の H4 で入れるときに新しい ADR にする。
     - A11(ADR-015): R-01 の延期の条件(main を Z1 まで explicit sync のクライアントに使わない)を受け入れる。(2026-10-09: Z1 で終わった)
     - D4: 設計書 v0.5 の注は書いたとおりに受け入れた(`architecture-proposal.md` の印を「ユーザーが確かめた(2026-10-09)」にした)。M1a / M1b の後回しの控え(git の外の `target/m1a-completion-pending.md`)も閉じた。
     - 決めていないもの(この答えの外): wlroots への報告(4 の扱い)、Smithay と drm-ffi の patch を upstream に出すか(ADR-002 決定 4)((2026-12-10)どちらもしない(基本的には): ADR-002 の追記「upstream へは出さない」、judgment-log 150 章の J-12538、J-12559)、M3-0 の D。
     - 門(本体、この文書を当てた木): `cargo fmt --all --check` と `check.sh` が緑(試験 2702 本、失敗 0、飛ばし 8。`target/premerge/final-check.log`)。
     - 残り: マージの前の文書のコミット(直前にユーザーに gpg-agent を準備してもらう)と、`git merge --ff-only m2`(ユーザーの承認)。
