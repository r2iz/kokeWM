# headless sway の grim を正解にしてよいことの確認(2026-09-29)

ネストの e2e(S2)は、ホストの画面を grim で撮り、クライアントが描いた既知の模様と比べる。その前提として、
「非表示の headless sway では、全面にタイルされたクライアントのバッファが、grim の画像と 1:1 で一致する」ことを確かめた。
計画 `docs/design/m1a-plan.md` の「grim を正解にした比較」の出典。

| ファイル | 内容 |
|---|---|
| `run.sh` | `target/scratch-oracle-r2/run.sh` の写し。`WLR_RENDERER` の gles2 / vulkan と、出力スケール 1 / 1.25 / 1.5 / 2 / 1.75 の組ごとに、専用の `XDG_RUNTIME_DIR` で headless sway を起動し、oracle クライアントの wl_shm バッファと grim の画像を比べる |
| `run.log` | `target/scratch-oracle-r2/run.log` の写し(結果) |
| `oracle.rs` | run.sh が起動するクライアント(`target/scratch-hostglobals/src/bin/oracle.rs` の写し。変更は先頭の SPDX 行だけ)。fractional-scale の preferred_scale と viewport でバッファを物理画素に合わせ、XRGB8888 の模様を wl_shm で渡す |
| `cmp.py` | バッファ(PPM)と grim(PPM)の完全比較(`target/scratch-hostglobals/cmp.py` の写し) |

結果(`run.log`)
- 1920x1080 のスケール 1 / 1.25 / 1.5 / 2 では、gles2 と vulkan の両方で最大差 0(全 6220800 バイトが一致)。
- 1.75 では論理サイズが割り切れず、grim は 1920x1079 を返す(比較の対象外)。

この正解の上で、Vulkan で描いた GBM の dmabuf を渡すスパイクを `../nested-spike/` で確かめた。

注(2026-12-15、公開のための片付け): `run.sh` の、作者のホームのディレクトリのパス(2 か所)は `~` で始まる形にした。ほかの行は変えていない。
