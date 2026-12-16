# U4: M2 の日常の試用(2026-10-07 – 08)

ユーザーが 2026-10-07 20:52 から 2026-10-08 02:51 JST に、VT のログインから `scripts/u4-session.sh --build session` で kokeWM をふだんのデスクトップとして使った(m2-plan 7.7)。設定はユーザーの `~/.config/kokewm`(`target/m2-u4/u4-config` を元にユーザーが置いた)。日常の作業は Wayfire に戻らずにこの中で行った。

| 実行 | ビルド | 長さ | 終了コード | 要約 |
|---|---|---|---|---|
| `20261007-205219` | 8e15791(波 9) | 53 分 | 0 | `exit status=0 gpu=idle census=ok validation_errors=0 clients_terminated=10 device=destroyed`。DP-2 の短い切れ 3 回は出力を残し、5 秒を越えた 2 回は出力を外して戻した(`kokewm.log`) |
| `20261007-214741` | 8e15791 | 0 分 | 0 | 起動してすぐ終えた(設定の確かめ) |
| `20261007-214825` | 8e15791 | 5 分 | 0 | 同上。この後、スナップの求め(m2-plan 15.11)で 1b4fe94 を作った |
| `20261007-220338` | 1b4fe94(スナップ) | 4 時間 48 分 | 0 | `exit status=0 gpu=idle census=ok validation_errors=0 clients_terminated=9 device=destroyed`。census の行 20(15 分ごと 19、終了 1) |

- 合わせて約 5 時間 46 分。4 つとも終了は設定のバインド(Super+Shift+E を 2 回)。ERROR の行 0、validation の誤り 0、コアダンプ 0。
- **WARN**(どの実行も同じ種類だけ): 起動の `Unable to become drm master`(Smithay がレンダーノードでも master を試す。上流の 30eb0c8 で直っていて、M3-0 の Smithay の上げで消える)、起動と hotplug の `Failed to destroy old mode property blob`(Smithay の atomic)、終了の `cutting the policy host … Broken pipe`(kokeWM が閉じる途中で C# のホストへの送りが失敗する。害はない。M3-0 で終了の間は INFO に下げる)。
- **census**(4 つ目、15 分ごと): RSS 199 MB → 288 MB、fds 160 → 214。増えたのはクライアント 11 → 16、surface 27 → 42、toplevel 3 → 7 と同じ時で、窓の数が変わらない間(13:18–15:03、15:33–16:33、16:48–17:48 UTC)は RSS も台帳も横ばい。台帳で 1 回目と終わりで違ったのは、クライアントに伴うキー(`gpu.image.imported_dmabuf`、`gpu.image.shm`、`vk_smithay.dmabuf_cache`、`vk_smithay.surface_textures`、`app.ime.text_inputs`、`surfaces`、`toplevels`)と、使ったカーソルの形の数の `cursor.images`(12 → 28)と、出力の合成の画像の大きさ(`gpu.image.compositor`)だけ。説明できない増え方はない(完了条件 8)。
- 終了で、ランチャ(wofi)から始めたプロセスの組が残り、`u4-session.sh` が TERM で終えた(`cleanup.txt`)。wofi は終わり、wofi の組で始まったアプリが kokeWM の後に残った。

## ユーザーの判定

2026-10-08 02:50 ごろ、チャットで:「U4は落としていいですか?機能以外の不満はないです」。ふだんの作業ができた。足りないのは機能(キャプチャと画面共有、タスクバー、左右半分などのスナップ、効果。M3〜M6)だけ。`notes.txt` はどの実行も空。

## 中身

`runs.tar.xz` は各実行の `start.txt`、`summary.txt`、`census.txt`、`exit-code`、`cleanup.txt`、`coredumps.txt`、そのときの `config.toml`(2026-12-13 に除いた。下の注)と `outputs.toml`(2026-12-15 に除いた。下の注)、kokeWM 自身のログの行だけの `kokewm.log`。入れていないもの: `env.txt`、`imported-*.txt`(環境の値)、`stdout.log` とクライアントの出力(fcitx5、wofi、mpv などの行。`kokewm.log` からも除いた)、`kernel.log`、`notes.txt`(空)、スクリプトの写し。kokeWM の行が持つのは、起動したプログラムの名前(alacritty、dolphin、wofi など)とクライアントの数だけで、題名、URL、打った文字、クリップボードは入っていない。

注(2026-12-13、公開のための片付け): `runs.tar.xz` を詰め直した。各実行の `config.toml`(4 つ)は、ユーザーの設定(`~/.config/kokewm/config.toml`)の写しなので、公開のために除いた。各実行の `outputs.toml`(4 つ)も、ユーザーの出力の設定(`~/.config/kokewm/outputs.toml`)の写しなので、2026-12-15 に同じく公開のために除いた。伏せたもの: モニタのシリアル(4 つの `kokewm.log`、4 か所)は EDID の fixtures と同じ形(`MASKEDSERIAL4`)に、ホームのディレクトリのパス(`kokewm.log` と `start.txt`、8 か所)は `~` で始まる形にした。tar の所有者を 0/0(番号だけ)にし、メンバーを名前の順に並べた。各メンバーの時刻とモード、ほかの行は変えていない。xz の設定(プリセットと CRC64)はもとと同じ。
