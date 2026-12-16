# drm-ffi(kokeWM の patch を当てた写し)

- 元: crates.io の `drm-ffi` 0.9.1(`drm-ffi-0.9.1.crate`。sha256 `51a91c9b32ac4e8105dec255e849e0d66e27d7c34d184364fb93e469db08f690`。`Cargo.lock` にあった checksum と同じ)。upstream は <https://github.com/Smithay/drm-rs> の `drm-ffi/`(`.cargo_vcs_info.json` の commit `08dee22f0dcfa4a73a18ca3a954d4f7c2c749c03`)。workspace の `Cargo.toml` の `drm-ffi = "=0.9.1"` と、Smithay の drm 0.14.1 が使う版。
- ライセンス: MIT(`LICENSE`。drm-ffi のまま)。この木の中の変更(`kokewm.patch`)も MIT で、upstream に出せる形にしてある。kokeWM の GPL-3.0-or-later のコードはここに置かない(SPDX のタグも付けない)。
- 写したもの: `.crate` の中身をそのまま(`.cargo_vcs_info.json`、`Cargo.lock`、`Cargo.toml`、`Cargo.toml.orig`、`LICENSE`、`src/`)。レジストリが展開の印に置く `.cargo-ok` だけは `.crate` にないので写していない。`Cargo.lock` と `Cargo.toml.orig` はビルドに使われない(依存の解決は workspace の `Cargo.lock`)が、`.crate` と比べやすいように残した。
- 使い方: workspace の `Cargo.toml` の `[patch.crates-io]` が `drm-ffi` をこの木に向ける。kokewm-core と Smithay の直接の依存と、drm 0.14.1(Smithay と gbm の下)の依存がこの写しを使う。`[workspace.dependencies]` の `=0.9.1` はそのまま。`Cargo.lock` の drm-ffi は source と checksum のない path の項目になり、他の依存は同じ版のままオフラインで解ける。workspace の member ではない(`cargo fmt`、clippy、`check-deps.sh` の表の外)。`check-forbidden.sh` はこの木も見る。

## patch(`kokewm.patch`)

ユーザーの決定(2026-10-08。M2 の Codex の束 B3 の仕分けの UD1 を推奨のまま「(a) drm-ffi を写して patch を当てる」。ADR-002 の追記)。

1. **`get_connector` の一時の mode**(`src/mode.rs`。B3-01、確かな critical): 0.9.1 は、大きさを問う GETCONNECTOR に `count_modes = 1` と、不変の束縛 `tmp_mode` から共有の参照を通して作ったポインタを渡す(`drm_mode.h` が大きさを問う呼び出しに求める一時の `drm_mode_modeinfo`)。カーネルは `count_modes >= mode_count` なら mode を書く(`drm_connector.c` の `drm_mode_getconnector`)ので、見える mode がちょうど 1 つのコネクタ(固定 mode の eDP、一部の HMD やアダプタ)では `tmp_mode` に書かれる。Rust Reference の「Mutating immutable bytes」に当たる言語の UB(不変の束縛のバイトと、共有の参照の指すバイトは不変)。modes の受け皿を渡さないときは、満たす側の呼び出しも同じポインタを渡す。`tmp_mode` を `let mut` にし、`addr_of_mut!` で渡す。今のコンパイラでは症状が出ない(アドレスは整数として ioctl に渡り、`tmp_mode` は書かれた後に読まれない)。
2. **2 回の ioctl の包みの受け皿**(`src/mode.rs`、`src/lib.rs`、`src/utils.rs`。B3-02 と、確かめ役が見つけた同じ形): 1 回目で数を問い、受け皿を確保して 2 回目で満たす包み 10 個(`get_resources`、`get_plane_resources`、`get_plane`、`get_property`、`get_property_blob`、`get_properties`、`list_lessees`、`get_lease`、`get_bus_id`、`get_version`)は、2 回目の答えの数で無条件に `Vec::set_len` した。2 回の間に要素が増えると(DP-MST のコネクタが現れる、放された blob の ID が別の blob に使われる)、カーネルは入る分だけ書くか何も書かずに新しい数を返すので、長さが capacity を越えるか、書かれていない要素に及んだ(debug のビルドでは `Vec::set_len` の事前条件で abort)。
   - 受け皿に入りきらない数が返ったら(blob は、問うた長さと違う長さが返ったら)、測り直して問い直す。満たす呼び出しは 8 回まで(`FILL_ATTEMPTS`)で、それでも増え続けたら `EAGAIN` を返す。決まりは `utils::fill_buffers` と `utils::kernel_filled` の 1 か所。
   - `get_properties` と `get_connector` は、カーネルに渡す property の数を、ID と値の 2 つの受け皿の capacity の小さい方にする(カーネルは ID と同じ数の値を書く。0.9.1 は ID の受け皿の capacity を渡したので、呼び手が大きい ID の受け皿を渡し、数が増えると値の受け皿の外に書かれた)。
   - 受け皿のポインタは `as_ptr` でなく `as_mut_ptr` から取る(カーネルがそれを通して書く。`Vec::as_ptr` の文書は、そのポインタで書くことを禁じている)。
   - `get_connector` の「2 回続けて同じ数が返るまで回る」loop はもとから数の増加を扱っているので、受け皿の数の決まり(上の 2 つ目)だけを足した。
3. **試験の継ぎ目と試験**(`src/ioctl.rs`、`src/fake_kernel.rs`、`src/tests.rs`): crate 自身の試験のビルド(`cfg(test)`)のときだけ、`ioctl_readwrite!` の ioctl は引数を偽のカーネルに渡す。偽のカーネルは、本物と同じく受け皿のアドレスを通して書く(入る分だけ書くものと、全部入るときだけ書くもの)。kokeWM や Smithay がこの crate を使うビルドは `cfg(test)` でないので、本物の ioctl のまま。

入れなかったもの: `get_connector` の loop の上限(B3-09。推測のまま。UD1 の 3 を推奨のまま「入れない」)。カーネルに数を毎回変える筋が見つからず、patch は確かな欠陥だけに保つ。M3-0 の Z1 で upstream の drm-rs を見直す。

## 試験

`cargo test --offline -p drm-ffi`(workspace の member でないので名前で選ぶ。`check.sh` が回す)。25 本。

- 赤(patch の 1 と 2 の前の包みで落ちる。2026-10-08 に、継ぎ目だけを足した写しで 1 本ずつ回して確かめた): `get_properties_asks_again_when_a_property_appears_between_the_calls`、`get_properties_gives_up_on_a_count_that_keeps_growing`、`get_resources_asks_again_when_a_connector_appears_between_the_calls`、`get_plane_resources_asks_again_when_a_plane_appears_between_the_calls`、`get_plane_asks_again_when_its_formats_grow_between_the_calls`、`get_property_asks_again_when_its_values_grow_between_the_calls`、`get_property_blob_asks_again_when_its_id_names_a_longer_blob`、`list_lessees_asks_again_when_a_lessee_appears_between_the_calls`、`get_lease_asks_again_when_an_object_appears_between_the_calls`、`get_bus_id_asks_again_when_the_bus_id_grows_between_the_calls`、`get_version_asks_again_when_a_name_grows_between_the_calls` は `Vec::set_len requires that new_len <= capacity()` で abort した(プロセスごと落ちるので 1 本ずつ回す)。`get_property_blob_asks_again_when_its_id_names_a_shorter_blob` は書かれていない 0 を返して落ち、`get_properties_gives_the_kernel_no_more_room_than_the_values_have` と `get_connector_gives_the_kernel_no_more_room_than_the_values_have` は、値の受け皿より多い数を渡したことを偽のカーネルが書く前に咎めて落ちた。
- 回帰(前から緑): 受け皿を渡さない包みは数だけを返し問い直さない(`get_properties_without_buffers_only_counts`、`get_resources_fills_only_the_buffers_it_is_given`、`get_property_blob_without_a_buffer_only_sizes`)、force_probe の 1 回目は mode の場所なし(`a_forced_probe_sizes_with_no_room_for_modes`)、encoder が増えたら問い直す(`get_connector_asks_again_when_an_encoder_appears_between_the_calls`)。
- 決まりの純粋な試験: `fill_buffers_*` の 3 本と `the_kernel_fills_a_buffer_only_when_the_count_fits_its_room`。
- 1 の UB は試験で見せられない。`the_sizing_call_lets_the_kernel_write_its_one_mode` と `..._with_no_buffer_for_modes` は、偽のカーネルが大きさを問う呼び出しで 1 つの mode を書く形を回すが、コンパイルされたコードは patch の前も後も同じことをするので、普通の `cargo test` では前から緑。抽象機械の UB を見分けるのは Miri だけで、patch の前は共有の参照から作ったタグ(Stacked Borrows の SharedReadOnly、Tree Borrows の Frozen)を通した書き込みとして UB を報告するはず(`cargo +nightly miri test -p drm-ffi -- sizing_call`)。このマシンのどの toolchain にも Miri がなく、入れるにはネットの取得が要るので、回していない。ユーザーの決定(2026-10-08)は「入れない」で、1 はコードとカーネル(`drm_connector.c` の書き込み)の読み合わせで確かめた。後で Miri を入れたら、patch の前後で上のコマンドを回して記録する。

`check.sh` は `kokewm.patch` がこの木から逆に当たること(patch と木が食い違っていないこと)を確かめる。`.crate` そのものと比べるには、cargo のキャッシュの `.crate` を展開して当てて比べる(キャッシュは `[patch]` の前に取ったもの。なければ crates.io から取り直す):

```sh
work=target/drm-ffi-check && rm -rf "$work" && mkdir -p "$work"
tar xzf ~/.cargo/registry/cache/index.crates.io-1949cf8c6b5b557f/drm-ffi-0.9.1.crate -C "$work" --strip-components=1
patch -s -d "$work" -p1 < third_party/drm-ffi/kokewm.patch
diff -r -x README.md -x kokewm.patch "$work" third_party/drm-ffi && rm -rf "$work"
```

upstream(Smithay/drm-rs)には報告しない(基本的には。2026-12-10、ユーザーの決定: ADR-002 の追記「upstream へは出さない」、judgment-log 150 章の J-12538。前はユーザーがマージの後に決めるとしていた: ADR-002 の決定 4、UD1 の 2 を推奨のまま)。

## 外し方

- upstream が同じ直しを入れた版に上げるとき: workspace の `Cargo.toml` の `[patch.crates-io]` の `drm-ffi` の行(節にほかの行がなければ節ごと)とこの木を消し、版のピン(`=0.9.1`)と、drm(Smithay の rev が決める)の要求をその版に合わせて `Cargo.lock` を解き直す。この木の試験は upstream にないので、直しが入ったことは upstream のコードを読んで確かめる。
- upstream が直さないまま版が動くとき(Smithay の rev を上げて drm や drm-ffi の版が変わる。M3-0 の Z1): 新しい版の `.crate` を同じく写し直し、`kokewm.patch` を当て直して、この文書の版と sha256 を書き換える。試験がすべて通ることを `check.sh` で確かめる。
