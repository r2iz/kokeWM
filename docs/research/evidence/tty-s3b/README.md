# S3b: CP4 のコミットでの確認(M1a 段階 4、2026-10-01)

ユーザーが VT3 のログインから `scripts/tty-run.sh flips600 roundtrip` を実行した(Wayfire は VT2 のまま)。被験体は debug ビルド、ビルドの ID は `633b143beb5b-e3b0c44298fc-e3b0c44298fc`(コミット 633b143 = M1a CP4 そのもの)。目的は、CP4 のコミットで確かめて S3 を受け入れのセッション 2 として確定すること、`tty-run.sh` の落ち着きの待ちと hotplug の記録を実機で確かめること、S3 の flips600 の HDMI-A-2 の件を確かめること。

| 実行 | 内容 | 終了コード | tty_report |
|---|---|---|---|
| `20261001-031804-flips600` | vkcube を 600 フレーム | 0 | PASS(注記: 終了の後の最初の写しが違い、3.1 秒で落ち着いた) |
| `20261001-031823-roundtrip` | vkcube、Wayfire との VT 往復 3 回 | 0 | PASS |

- `runs.tar.xz`: 2 つの実行のディレクトリ(`env.txt`、スクリプトの写し、`rt/`、pid、空の `dbus.log` と `cleanup.txt` は除いた)。新しく `hotplug.log`(カーネルの DRM の uevent)と、flips600 の `state-after-first.txt` がある。
- 注(2026-12-13、公開のための片付け): `runs.tar.xz` を詰め直した。伏せたもの: journal の行の頭のホスト名(roundtrip の `kernel.log` と `desktop.log`、492 か所)は `host` に、モニタのシリアル(その `desktop.log`、3 か所)は EDID の fixtures と同じ形(`MASKEDSERIAL4`)に、ホームのディレクトリのパス(2 つの `cmd.txt`、8 か所)は `~` で始まる形にした。tar の所有者を 0/0(番号だけ)にし、メンバーを名前の順に並べた。各メンバーの時刻とモード、ほかの行は変えていない。xz の設定(プリセットと CRC64)はもとと同じ。
- 解析は統合担当が行い、2 つの説明(取りこぼしの原因、hotplug)を反証役が確かめた。
- ユーザーの目視: ふつうに動いた。要約の hotplug の数は 16(roundtrip)。

## 結果

**判定**: 2 回とも PASS。flips600 は submitted 601、待たれていたフリップ 598 回で取りこぼし 0。roundtrip は VT 切り替え、pause、resume が 3 回ずつで、`census after resume changes=[]` が 3 回。どちらも許可リストの外の WARN / ERROR は 0、IN_FENCE は implicit 0、終了は VT3 の上。

**落ち着きの待ちと HDMI-A-2**(S3 の flips600 の FAIL の答え)
- flips600 の終了の後の最初の写しで、また HDMI-A-2 が `disconnected` / `disabled` と読めた。待ちが働き、3.1 秒で前と同じになった(`state-after-first.txt` の 1 行目「settled after 3.1 s」)。roundtrip は待たずに同じだった。
- `hotplug.log` の HOTPLUG=1 の uevent は、flips600 で 4、roundtrip で 16。すべてが(1 つを除き)コネクタ 544(HDMI-A-2)。
- kokeWM が HDMI-A-2 を消すたびに(開始の AllOff と、activate ごとの `reset_state`。5 回)、その後に 4 つの uevent が決まった間隔で続いた: +8.28–8.30 秒、+10.28–10.35 秒、+10.48–10.92 秒、+12.61–13.08 秒。1 つ目と 2 つ目、3 つ目と 4 つ目の間は約 2 秒で、HDMI-A-2 の AV アンプが、入力の信号がなくなった後に HPD を 2 回下げては戻す(待機への移り)と読める。
- kokeWM は AllOff の後に HDMI-A-2 に触らず、M1a には hotplug の源(udev)がないので、これは kokeWM に影響しない。S3 の flips600 の FAIL は、この揺れを 1 回だけの写しが拾ったもので、kokeWM の不具合ではないと確かめられた。

**roundtrip の取りこぼし 2 回**(0.04 %。往復では記録だけで、条件にはしていない)
- seq 1198(resume の modeset の 4 フレーム後、present の CPU 時間 11.5 ms)と seq 2393(3 フレーム後、18.5 ms)。ふだんの present は中央値 0.38 ms。
- どちらも、Wayfire が「Disabling seat」の約 0.3 秒後に遅れて最後の出力を片付けた(「disabling output: DP-4」「transfer views from DP-4 -> NOOP-1」)直後に描き始めたフレームだった(11.1 ms 後と 21.5 ms 後)。S3 の 3 回と合わせた 6 回の resume のすべてで、遅れはこの行の 0.9–6.4 ms 後に始まり、kokeWM の中の時点(Enable、modeset、commit の戻り)を起点にすると説明できない。遅れるフレームの番号も、modeset からこの行までの時間に合わせて +2 から +4 に動く。その 100 ms の間に、デスクトップの KDE / Qt のアプリと Wayfire が一斉にログを書いていた。
- 別の説明(resume の `reset_buffer_ages` が画面のスロットを捨て、新しい GBM のバッファと Vulkan の import が要る)は、コストが 0.4–0.6 ms と小さく、+1 フレームか modeset のフレームに固定されるので当たらない。
- 残る問い: 待ったのが CPU の順番か、カーネルのロックか、GPU かは、このログでは分からない。3 回目の resume の遅れは小さく(3.0 ms)、外の負荷の大きさで変わる。

## 受け入れ

ユーザーの決定(決めること 8、2026-10-01): **S3 と S3b を合わせて、受け入れのセッション 2(TTY)に数える**。S3 は CP4 のレビューの前のビルドで全シナリオを通し、S3b は CP4 のコミットで flips600 と VT 往復 3 回(台帳の復帰を含む)を通した。CP4 の修正は、S3 で通った経路の振る舞いを変えない(失敗の経路、テスト、台帳の比較の緩和、判定の側)。

## M1b へ

- resume の後の遅れ: 受け入れの条件にはしない(resume ごとに 1 回、隣の VT のデスクトップが出力を失う間だけ)。原因を分けるため、stats にフレームごとの run_delay(`/proc/thread-self/schedstat`)と自発 / 非自発の切り替えの数、DRM の事象の dispatch の時刻を足し、present を描画と commit に分ける。デスクトップのアプリを閉じた場合と開いた場合、kokeWM の優先度を上げた場合の比較を 1 回行う。release ビルドでも測る。
- hotplug の源を足すときは、AllOff と activate の後 8–13 秒に HDMI-A-2 の uevent が 4 つ来る前提で、2.5 秒以上のまとめ(または 5 秒の安定)を置く。hotplug の処理から強制のプローブをしない(DP-3 は同じポートの HPD を共有し、AUX の検出に約 0.68 秒かかり、その間カーネルのロックを持つ)。駆動しない出力を消さない(または点けたままにする)と揺れが起きないかを 1 回試す。
