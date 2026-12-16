# wayland-backend(kokeWM の patch を当てた写し)

- 元: crates.io の `wayland-backend` 0.3.17(`wayland-backend-0.3.17.crate`。sha256 `38a91b4eaddff87b1cd1074985e3713da4af2c49742d1b356b2c01670a67a078`。`Cargo.lock` にあった checksum と同じ)。upstream は GitHub の Smithay/wayland-rs の `wayland-backend/`(`.cargo_vcs_info.json` の commit `72f7fe0d9e99cb720ed57ade0c3077aec533b6ab`)。Smithay の下の wayland-server 0.31.14 と、kokeWM の wayland-client 0.31.15 が使う版。
- ライセンス: MIT(`LICENSE.txt`。wayland-backend のまま)。この木の中の変更(`kokewm.patch`)も MIT で、upstream に出せる形にしてある。kokeWM の GPL-3.0-or-later のコードはここに置かない(SPDX のタグも付けない)。
- 写したもの: `.crate` の中身をそのまま(`.cargo_vcs_info.json`、`CHANGELOG.md`、`Cargo.lock`、`Cargo.toml`、`Cargo.toml.orig`、`LICENSE.txt`、`build.rs`、`src/`、`tests/`)。この `README.md` は `.crate` の upstream の `README.md`(crate の説明)を置き換えた(`.crate` に残っている)。レジストリが展開の印に置く `.cargo-ok` は `.crate` にないので写していない。`Cargo.lock`、`Cargo.toml.orig`、`CHANGELOG.md`、`tests/` はビルドに使われないが、`.crate` と比べやすいように残した。
- 使い方: workspace の `Cargo.toml` の `[patch.crates-io]` の `wayland-backend = { path = "third_party/wayland-backend" }` が、Smithay の wayland-server(合成器の側。kokeWM は rs の server を使う)と kokeWM の wayland-client(ネストの backend とテストのクライアント。rs の client)の依存をこの写しに向ける。kokewm-core の `wsi-client`(試験の WSI のクライアント)は wayland-client の `system` で libwayland の client を使い、そのときの client の側には 2 の直しは当たらない(server の側は同じ)。`Cargo.lock` の wayland-backend は source と checksum のない path の項目になり、ほかの依存は同じ版のままオフラインで解ける。workspace の member ではない(`cargo fmt`、clippy、`check-deps.sh` の層の表の外。ライセンスの規則は manifest の `license = "MIT"` を読む)。`check-forbidden.sh` はこの木も見る。`check-spdx.sh` は `third_party/` を見ない。

## patch(`kokewm.patch`)

1 と 2 は M8 の普段使いの Firefox が落ちた件(2026-11-24。`docs/design/judgment-log.md` 135 章の W4、J-10136、J-10173 以後)で、出どころ A で採った(**ユーザーの承認待ち**。ADR-002 決定 4。Smithay の patch 14–16 と一緒に聞く。135.1 の J-10113)。**2026-11-26 にユーザーが承認した**(Smithay の patch 14–17 と一緒に「全部承認」。`docs/design/judgment-log.md` 143 章の J-11001。ADR-002 の追記の注)。3 は M8 の Codex の見直し R の C6-2 の直しで、ユーザーが 2026-11-26 に足すことを承認した(R の問い 4。`docs/design/judgment-log.md` 145 章の J-11131)。値と終え方は 145 章の W4 の行。upstream(Smithay/wayland-rs)には出さない(基本的には。2026-12-10、ユーザーの決定: ADR-002 の追記「upstream へは出さない」、judgment-log 150 章の J-12538。前はユーザーが決めるとしていた)。

kokewm が開けるファイルの上限(当時 soft の `RLIMIT_NOFILE` が 20000)に届くと、カーネルはクライアントの `sendmsg` のバイトを渡し、入れられない fd を落として `MSG_CTRUNC` を立てる(Linux 7.3.4 で確かめた。下の試験の 1 本目)。0.3.17 はそれを見なかった。

1. **`MSG_CTRUNC` で、その接続を終える**(`src/rs/socket.rs`、`src/rs/server_impl/client.rs`): 0.3.17 の `Socket::rcv_msg` は `recvmsg` の旗を読まず、届いた fd だけを列に積んだ。fd を落とされた要求(Firefox の `zwp_linux_buffer_params_v1.add`)は、完全な形で届いても fd がないので「もっと読む」と待ち、クライアントが次に fd を運ぶ要求の fd を取り、それ以後の fd はどれも 1 つずつずれた。Smithay の dmabuf の大きさの確かめが、ずれた小さい fd に `Invalid stride … for plane 0` の out_of_bounds を送り、Firefox は落ちた。patch の後: `rcv_msg` は `MSG_CTRUNC` を見ると、届いた fd を閉じて `FdsLost`(種類 `Other` の `io::Error`)を返す。この接続はもう読まない(列の fd と要求の対応が壊れているため)。server は、そのクライアントに `wl_display.error` の `implementation`(3)を「the compositor could not receive the file descriptors this client sent (it is out of file descriptors, or more than 28 were sent at once)」で送り、そのクライアントだけを終える。client は `FdsLost` を接続の誤りとして残す(ほかの読みの誤りと同じ。kokeWM のネストの backend はホストを失ったとして終わる)。28 は `recvmsg` の受け皿(`MAX_FDS_OUT`)で、1 回の `sendmsg` でそれより多くを送られたときも同じ。
2. **fd のない完全な要求は誤り**(`src/rs/server_impl/client.rs`、Linux と Android だけ): Unix のソケットでは、`sendmsg` の fd はそのバイトの最初の 1 バイトと一緒に届く。だから、完全な形で届いた要求の fd が列にないのは、クライアントが送らなかったとき(落とされたのは 1 の `FdsLost`)。0.3.17 は待ち、次の要求の fd を渡した。patch の後: `wl_display.error` の `invalid_method`(1)を「`INTERFACE@ID.REQUEST` is missing its file descriptor」で送り、そのクライアントだけを終える(libwayland の server も、fd のない要求を wl_display の invalid_method で終える。記憶から。確かめていない)。ほかの OS は今のまま待つ。

3. **要求に取られない fd を 1024 より多く溜めた接続を終える**(`src/rs/socket.rs`、`src/rs/server_impl/client.rs`): 0.3.17 の `BufferedSocket` は、受けた fd をそれを取る message が来るまで上限なく列に積んだ。1 バイトに fd 28 個を付けた `sendmsg` を繰り返すクライアントは、どの要求にも取られない fd で合成器の fd の表を埋め、ほかのクライアントの fd はカーネルに落とされた(1 で code 3)。patch の後: `fill_incoming_buffers` は、受けた後に列の fd が `MAX_FDS_QUEUED`(1024。libwayland の `wl_connection` の `fds_in` と同じ数。記憶から、手元の libwayland の源では確かめていない)を越えると、列の fd をすぐ閉じて `FdsPastLimit`(種類 `Other` の `io::Error`)を返す。この接続はもう読まない。server は、そのクライアントに `wl_display.error` の `no_memory`(2)を「this client sent more than 1024 file descriptors that no request has taken」で送り、そのクライアントだけを終える。client は `FdsPastLimit` を接続の誤りとして残す。libwayland のクライアントは 28 個ごとにバイトと一緒に flush するので、正当なクライアントの列はこの上限よりずっと少ない。

どれも、fd が足りているときの道は変えない(下の留めの試験)。kokeWM の側の上限そのもの(上げる、知らせる、1 つのクライアントを抑える)は 135 章の W1 と W2(`app::fd_limit`、`app::fd_pressure`、`app::dmabuf`)。

入れなかったもの: 落ちた fd を送り直してもらう道(Wayland のプロトコルにない)。server が `send_event` で fd を dup できないときにそのクライアントを `ConnectionClosed` で黙って切る道(`src/rs/server_impl/client.rs` の `send_event`。合成器の上限が尽きているときだけ。kokeWM の上限は W1 で hard まで上がった)は 0.3.17 のまま。

## 試験

この crate 自身の試験は回らない: dev-dependencies(`concat-idents` など)がこの機械の cargo のレジストリにないので、オフラインでビルドできない。member でなく dev-dependencies を持つ crate は、cargo が名前での試験も断る(Smithay と同じ。`scripts/test-smithay.sh` の頭)。そこで試験は kokewm-core の `app::fd_loss_tests`(`crates/kokewm-core/src/app/fd_loss_tests.rs`。GPU なし)にある。どれもプロセスの fd の表を埋める(testkit の `fd_table::FullFdTable`: soft の上限を開いている一番上の fd + 64 に下げ、空きを `/dev/null` の複製で埋める)ので、1 本ずつ自分のプロセスで回る(testkit の `own_process::run_alone`: 試験のバイナリをその試験だけ、`--test-threads=1` で起こし直す。共有の試験のプロセスの上限には触れない)。server は wayland-backend そのもの(Smithay の wayland-server の下と同じ)で、`zwp_linux_buffer_params_v1.add` のように fd を運ぶ `add` を持つ試験の interface を出し、client は wire を手で書く(どの `sendmsg` に何の fd が乗るかを試験が決める)。

- `a_kernel_at_the_limit_delivers_the_bytes_and_drops_the_fds_with_ctrunc`(カーネルの前提の留め。この crate を使わない): 表が埋まっていれば 8 バイトと fd 0 と `MSG_CTRUNC`、空きが 1 つで 2 つ送れば最初の 1 つと `MSG_CTRUNC`、空きがあれば 2 つ。
- `an_add_whose_fd_was_dropped_ends_its_client_and_takes_no_other_fd`: 落とした時に code 3 で終わり、どの要求もほかの要求の fd を取らない。
- `an_add_sent_without_its_fd_ends_its_client_with_invalid_method`: fd なしの `add` はすぐ code 1。
- `a_client_whose_fd_was_dropped_is_told_at_the_drop`: 落とした時に code 3 を受ける(0.3.17 では、その後 4 KiB が server の受け皿を埋めた時に `ConnectionClosed` で黙って切られた。2026-11-16 の Firefox の「Broken pipe」)。
- `with_room_each_add_gets_its_own_fd`(留め): 空きがあれば `add` はそれぞれ自分の fd を取る。
- `a_client_whose_fds_no_request_takes_is_ended_past_1024`(3。表は埋めない。自分のプロセスの soft の上限を 4096 に上げる): 1 バイトと fd 28 個の `sendmsg` で `noop` 5 つ分のバイトを送ると、37 回目の受けで列が 1036 個になって code 2 で終わり、`noop` は 4 つ、server のプロセスの fd は前より増えない。
- `client_side::a_client_whose_event_fd_was_dropped_gets_a_connection_error`(rs の client。`wsi-client` のビルドでは外す): client が埋まった表でイベントの fd を落とされると、読みが `FdsLost` を返し、`wl_keyboard.keymap` がほかのイベントの fd を取らない。
- `fixture_tests::a_dmabuf_plane_dropped_at_the_limit_ends_that_client_alone`(L2。kokeWM の合成器): 試験のクライアントの `zwp_linux_buffer_params_v1.add` の面の fd が kokeWM の上限で落ちると、そのクライアントだけが wl_display の code 3 で終わり、もう 1 つのクライアントは続き、dmabuf は作られない。

3 の赤(2026-11-27。記録は git の外の `target/m8/cx/w4/g1-fds/C6-2a/`): 3 の前の写しで、クライアントは終わらず、`noop` は 5 つ、server の fd は 1120 増えた。1 と 2 の赤(135 章の J-10173 以後。記録は git の外の `target/m8/fds/fix/w4/red/`): patch を当てない写しで、留めでない 5 本がそれぞれ述べた理由で落ちた(落とした `add` 0 が次の `add` 1 の 1 MiB の fd を取った、fd なしの `add` も同じ、4.7 KiB の後に `Closed`、client の読みは `WouldBlock` で次の keymap の fd を取った、L2 は終わらずに止まった)。留めの 2 本は、それぞれ 1 行の変異(試験の表の埋めの直後に空きを 1 つ返す、patch の後の `rcv_msg` が届いた fd を列に積まずに閉じる)で落ちた。

`check.sh` は、`kokewm.patch` がこの木から逆に当たること(patch と木が食い違っていないこと)と、`Cargo.lock` が wayland-backend をこの写し(0.3.17 の path の項目)だけに解くこと(wayland-rs か Smithay を上げて別の版が求められると、cargo は警告だけで `[patch]` を使わなくなり、この直しが黙って外れるため)を確かめる。`.crate` そのものと比べるには、cargo のキャッシュの `.crate` を展開して当てて比べる(キャッシュは `[patch]` の前に取ったもの。なければ crates.io から取り直す):

```sh
work=target/wayland-backend-check && rm -rf "$work" && mkdir -p "$work"
tar xzf "${CARGO_HOME:-$HOME/.cargo}"/registry/cache/index.crates.io-1949cf8c6b5b557f/wayland-backend-0.3.17.crate -C "$work" --strip-components=1
patch -s -d "$work" -p1 < third_party/wayland-backend/kokewm.patch
diff -r -x README.md -x kokewm.patch "$work" third_party/wayland-backend && rm -rf "$work"
```

`kokewm.patch` は英語の前置きの後に、変えたファイルごとの `diff -u`(`a/` と `b/` の名)を置く。作り直すときは、展開した `.crate` の同じファイルと比べて同じ形で書き、上の比べで確かめる。

upstream(Smithay/wayland-rs)が 0.3.17 の後に同じ直しを入れたかは、ネットなしでは確かめていない。報告もしない(基本的には。2026-12-10、ユーザーの決定: ADR-002 の追記「upstream へは出さない」。前はユーザーが決めるとしていた: ADR-002 の決定 4)。

## 外し方

- upstream が同じ直しを入れた版に上げるとき: workspace の `Cargo.toml` の `[patch.crates-io]` の `wayland-backend` の行とこの木を消し、`scripts/check.sh` のこの写しの 2 つの確かめと `scripts/test-smithay.sh` の行を外して、`Cargo.lock` を解き直す(その版を取る取得が要る)。kokewm-core の `app::fd_loss_tests` は upstream の版のまま通るはず(通らなければ直しが同じでない)。
- upstream が直さないまま版が動くとき(wayland-rs か Smithay を上げて wayland-backend の版が変わる): 新しい版の `.crate` を同じく写し直し、`kokewm.patch` を当て直して、この文書の版と sha256 と `check.sh` の版の文字を書き換える。試験がすべて通ることを `check.sh` で確かめる。
