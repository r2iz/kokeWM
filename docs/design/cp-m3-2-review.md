# CP-M3-2 の Codex の見直し(記録)

- ステータス: 記録(2026-10-10、直しの波の統合の時点)。束 F1–F3 の見直し、仕分け、直しの波(F1、F2、F3 の 3 つの束)、統合(CP-M3-1b の直しの波と一緒に、3bec7fa の上)と門まで。
- 範囲: ブランチ `m3` の 7d05bff..3bec7fa(M3 の波 4: C3、カーソルのセッション、C4、P5、P1 の e2e、P6a、P6b、P7、P4 の残り、R3 と R4 の e2e)。
- 元の記録(どれも git の外。ここには要点と ID だけを書き、Codex の答えそのものは写さない): Codex の答え `target/codex-review/cp-m3-2/F<n>.md`、その仕分け(統合の指示に写したもの)、直しの作業者と見直しの報告(統合の指示)、赤の記録(`target/m3/cp2-fix/red/<ID>/`)、patch(`target/m3/cp2-fix/F<n>.patch`)。安い minor の結果のファイル(`target/codex-review/cp-m3-2/results-minors`)は作られなかった。
- 判断: `docs/design/judgment-log.md` の 18 章(F1 は J-603–J-608、F2 は J-609–J-628、F3 は J-629–J-632、統合は J-633 から)。
- 略: `core/` = `crates/kokewm-core/src/`、`kp/` = `crates/koke-pipewire/src/`、e2e = `crates/kokewm/tests/e2e/`。判定と重さの言葉は M2 の記録(`docs/design/m2-codex-review.md` の 4 章)と同じ。

## 0. 要約

- **回した**: F1–F3 の 3 つの束。3 つとも終了コード 0 で、1 回で完了した。回し直しはない。Codex は読むだけで、何も実行していない。
- **指摘**: Codex は 20 件(critical 1、major 18、minor 1)。仕分けの後は critical 1、major 6、minor 13。判定は確か 19、重複 1(F2-3 = CP-M3-1b の E1-06)、取り下げ 0。ユーザーの決定が要る項目はなかった。
- **確かな critical**(1 件): F1-01(カーソルのセッションがある間、cursor surface の hotspot と subsurface で毎ループ overflow の panic。どのクライアントからでも起こせる)。**直した**。
- **確かな major**(6 件): F1-02(隠したカーソルで leave が出ない)、F1-06(オフスクリーンの L3 が空振りで通る)、F2-5(メタデータのカーソルがない)、F2-6(`RecordWindow` が必ず失敗する)、F2-7(P5 と P1 の e2e が画素とメタを読まない)、F3-04(restore token の e2e が 2.2 の 3 を測らない)。**6 件とも直した**。F3-04 の直した試験と赤の probe は、全部の段でしか回せないので統合で回した(7 章)。
- **minor**(13 件): F2-3 は CP-M3-1b の E1-06 の lease で根が直った。ほかの 12 件(F1-03、F1-04、F1-05、F1-07、F2-1、F2-2、F2-4、F2-8、F3-01、F3-02、F3-03、F3-05)は安い minor の波を回さなかったので、後に回した(5 章)。
- **F2 の束が見つけて直した製品の不具合**(仕分けの外。試験を強めて見えた): 修飾子を 1 つだけ受ける消費者に、DONT_FIXATE のまま形式が決まらなかった(J-618)。LINEAR の dmabuf と memfd に `SPA_DATA_FLAG_MAPPABLE` がなく、写す消費者が読めなかった(J-619)。

## 1. 束の記録

| 束 | 中身 | モデル | tokens | Codex の重さ | 仕分けの後 | 判定(確か / 推測 / 取り下げ / 重複) |
|---|---|---|---|---|---|---|
| F1 | キャプチャの C3、C4 とカーソルのセッション(`core/app/capture.rs`、`core/app/cursor.rs`、オフスクリーン、キャプチャの時計、debug capture) | gpt-6.1-sol、fast、medium | 167,295 | 1 / 5 / 1 | 1 / 2 / 4 | 7 / 0 / 0 / 0 |
| F2 | PipeWire と ScreenCast(P5、P1 の e2e。`kp/`、`core/app/screencast`) | gpt-6.1-sol、medium | 149,070 | 0 / 8 / 0 | 0 / 3 / 5 | 7 / 0 / 0 / 1 |
| F3 | portal の面と e2e(P6a、P6b、P7、R3 と R4 の e2e。`core/app/portal.rs`、`core/app/screenshot`、e2e) | gpt-6.1-sol | 230,380 | 0 / 5 / 0 | 0 / 1 / 4 | 5 / 0 / 0 / 0 |
| 計 | — | — | 546,745 | 1 / 18 / 1 | 1 / 6 / 13 | 19 / 0 / 0 / 1 |

## 2. 仕分けの規則

CP-M3-1b の記録(`docs/design/cp-m3-1b-review.md`)の 2 章と同じ。CP-M3-1b の仕分け(E1–E3)と照らした: F2-3 は E1-06 の重複、F1-04 は E1-04 と同じ型だが別のもの。Codex の当座の案のうち、F2-5 の `NotSupported`(xdp-gnome はメタデータを常に広告するので OBS と libwebrtc のキャプチャが全部失敗する)、F2-6 の早い拒否(利用者に違いがない)、F2-8 の回復の相(GBM の dmabuf と memfd はロストを越えて生きる)は採らない。

## 3. 各束の仕分けの表

仕分けの表をそのまま写し、その後に直しの結果を書く。

### 3.1 F1(キャプチャとカーソルのセッション)

仕分けの注: Codex は exit 0 で終わり、出力も完全だった(gpt-6.1-sol、fast、reasoning medium、167,295 tokens、再試行なし)。stderr の末尾は本文と tokens の行だけで、レビューに響くエラーはない。7 件すべてを 3bec7fa のコード(git show)、third_party/smithay の image_copy_capture、/usr/share/wayland-protocols の ext-image-copy-capture-v1.xml で確かめ、7 件とも「確か」と判定した。重大度は 3 件下げた。F1-03 は major から minor(ずれるのは画面の縁でカーソル 1 個分の帯の中だけ。その規則は ADR-010 の追記 C3 の 6 に書いてある)。F1-04 は major から minor(1 フレームだけの食い違い。hotspot だけが変わる場合は、cursor surface を使うクライアントにしか起きない)。F1-05 も major から minor(commit-timing を使い、どの出力にも映らず、キャプチャ中の窓に限られ、ずれも 1 interval 未満)。F1-01 は critical のままにした。Smithay の Point の減算は飽和するが、kokeWM の cursor_capture は i32 の生の `-` を使う。session のプロファイルは overflow-checks = true で、cursor_size は follow_capture_sources からループの 1 回ごとに呼ばれる。CP-M3-1b の results.json とも照らしたが、重複はない。ただし F1-04 は E1-04(完了の時点の transform を付ける)と同じ型で、修正では両方を Drawn に持たせるとよい。

| ID | Codex | 判定 | 重大度 | 要旨 | 直し方（テストを先に） |
|---|---|---|---|---|---|
| F1-01 | critical | 確か | critical | cursor_capture の `hotspot - bounds.loc` が i32 の生の減算。subsurface を (-1,0)、hotspot を i32::MAX にすると、カーソルのセッションがある間、毎ループで overflow による panic になる（session のプロファイルは overflow-checks あり）。どのクライアントからでも起こせる | capture/tests.rs の L2 で、MAX/-1 と MIN/+1 の 2 本を panic で赤にする → checked_sub? |
| F1-02 | major | 確か | major | カーソルを隠しても（画素のない surface でも）位置の Some を送り続けるので、leave が出ず、受け手が古い絵を出し続ける | L2 で「ready → set_cursor(NULL) → leave → 戻すと enter」を見る → 絵がなければ set_cursor_pos(None)（F1-03 を直せば吸収できる） |
| F1-03 | major | 確か | minor（下げた） | enter と leave を、絵の交わりではなく先端が中にあるかで決めている（プロトコルと違う。ADR-010 の追記 C3 の 6 の規則）。影響は縁のカーソル 1 個分の帯だけ | L2 で縁の部分交差と回った出力を見る → i64 で絵の矩形と源が交わるかで判定し、ADR を直す |
| F1-04 | major | 確か | minor（下げた） | hotspot を毎ループ今のもので送り、そのあとに前に描いた絵の ready を出すので、1 フレームだけ世代がずれる。hotspot だけが変わったときは ready が来ない（cursor surface のときだけ）。E1-04 と同じ型だが重複ではない | 偽の描き手で完了を遅らせる L2 を 2 本足す → hotspot を Drawn に持たせ、deliver で送ってから success する。hotspot の変化を強制の理由にする。E1-04 の transform も一緒に直す |
| F1-05 | major | 確か | minor（下げた） | キャプチャの時計が timed commit を now + interval まで離すので、描く時刻の presented より最大 1 interval 早く当たる（commit-timing を使う、隠れていてキャプチャ中の窓に限る） | barrier_tests.rs の L2 で、目標の前の刻みでは当たらないことを見る → shows_at を Pacer で分ける（Capture と Fallback は now）。ADR-019 と ADR-010 に書き足す |
| F1-06 | major | 確か | major | オフスクリーンの L3 の 2 フレーム目に描く BRIGHT は、SDR の後で CLIPPED と同じ画素になり、期待も 1 フレーム目のまま。そのため描画や encode を省いても通る | SDR の後も違う色にし、CPU の reference に変化を重ねる。copy で record を消すと赤になることを一度確かめる |
| F1-07 | minor | 確か | minor | debug capture の path を要求の時点（wait）で書き換えるので、まだ届いていない、断られた、壊されたフレームの道が出る | L2 で「shm が届く → dmabuf を要求 → abort」なら shm のまま、最初の abort なら空のままを見る → path を Drawn に運び、deliver で更新する |

| ID | 結果 | 赤から緑にした試験 |
|---|---|---|
| F1-01 | **直した**。`cursor_capture` の hotspot から木の角を引く所を `checked_sub(...)?` にした(i32 に収まらなければ絵なし)。仕分けの 2 本目(hotspot が `i32::MIN`、subsurface が (1, 0))は Smithay の外接矩形がいつも原点を含むので届かず、y の軸の形に替えた(J-603) | L2 `app::capture::tests` の `a_cursor_surface_whose_hotspot_x_is_past_i32_from_its_bounds_shows_no_cursor` と `..._y_...`(直す前は cursor.rs:250 と :251 で overflow の panic) |
| F1-02 | **直した**。絵がなければ `tell_cursor` は `set_cursor_pos(None)` だけを送り、hotspot は送らない。待つフレームは絵が戻るまで待つ(J-604) | L2 `a_cursor_session_leaves_while_the_cursor_shows_nothing`(`hide_cursor` と、null のバッファの cursor surface の両方。戻すと Enter、Hotspot、Position の順。直す前は `!told.on` で落ちた) |
| F1-06 | **直した**。2 つ目のフレームは不透明の cyan を変えた矩形だけに描き、CPU の reference は背景にその変化を重ねたもの。前後の reference が違うことも断言する(J-606) | koke-render の L3 `an_offscreen_frame_encodes_into_its_captures_only`。写しで 2 つ目の `frame.record` を消すと 120 画素(20 × 6、変えた矩形)違って落ちた |
| F1-03、F1-04、F1-05、F1-07 | 後に回した(5 章) | — |

testkit に `create_subsurface` の親を `impl Into<ClientSurface>` に、`unmap_cursor_surface`、`remap_cursor_surface`、`CursorTold::events` を足した(J-605)。文書は ADR-010 の追記 C3 の 6 と 10 と architecture.md をその場で直した(J-607)。

### 3.2 F2(PipeWire と ScreenCast)

仕分けの注: Codex (gpt-6.1-sol, medium) exited 0 on the first try. It reported 8 majors and ran nothing. F2.err only has non-fatal MCP noise. Triage result: 3 stay major (F2-5 cursor metadata, F2-6 RecordWindow, F2-7 e2e strength). F2-1, F2-2, F2-4 and F2-8 are confirmed but downgraded to minor: they need an unusual negotiation (a renegotiation to another modifier, only CCS shared, or a consumer below 2 fps), or the behaviour is already right and only the docs and tests overclaim. F2-3 duplicates E1-06 (cp-m3-1b): the ring takes returns by slot alone, and real PipeWire removes every buffer at once (clear_buffers), so a partial removal does not happen. F2-5 and F2-6 are the open items J-517, J-518 and J-553, which CP-M3-2 was asked to check. Codex's interim fixes for them are not adopted. Refusing cursor-mode=2 would break capture entirely for OBS and libwebrtc, because xdp-gnome advertises metadata mode unconditionally. Refusing RecordWindow early changes nothing for the user. The real fixes (SPA_META_Cursor, and window casts through C3's offscreen capture) belong in the fix wave. Codex's F2-8 recovery phase is also not adopted: GBM dmabufs survive a device loss (allocator.rs), so swapping buffers is not required. What is needed is a test against real PipeWire and docs that match.

| ID | Codex | 判定 | 重さ | 要点 | 直し(赤から) |
|---|---|---|---|---|---|
| F2-1 | major | 確か | minor(下げた) | `fixed` が修飾子・fourcc を鍵にせず、Format の消去でも消えない。修飾子を 1 つだけ共有する消費者が直接 Fixed を取ると EnumFormat が全部のまま残るので、同じノードが別の修飾子で再交渉すると A の stride・面数で Buffers を出す。fixate の道では EnumFormat が A だけになり起きない | stream.rs の試験: 修飾子ごとに stride が違う allocator で Fixed(LINEAR)→memfd→Fixed(4_TILED) の Buffers が 4_TILED のものであることを確かめる。`fixed` を (w,h,fourcc,modifier) を鍵にする |
| F2-2 | major | 確か | minor(下げた) | plane_size(1 枚目の stride×高さ)を全部の面の maxsize と chunk.size に書き、offset も勘定しない。多面の CCS(DG2 の RC_CCS_CC)で誤るが、4_TILED と LINEAR が先で、GBM はそれらを単面・offset 0 で作る。m3-plan P5 の残りに記録済み | 試験: 2 面を返す修飾子を fixate が固めない(次の修飾子か memfd に落ちる)。当座は多面か非零の offset の dmabuf を作れないものとして扱い、後で面ごとの size を持たせる |
| F2-3 | major | 重複(E1-06) | minor | 1 つの Removed で ring 全体を clear し、在途の Drawn や riding が古い slot を返して別のバッファを Free にする(riding のバッファは fresh にも戻らない)。根は E1-06(slot だけで返す)。本物の PipeWire は clear_buffers で全部を同じ dispatch で消すので、部分的な除去は起きない | E1-06 と一緒に直す。fake で部分的な除去→C の再取得→B の配送の失敗→C が二重に取れないことを確かめる赤。返却を BufferId 引きにし、世代の札を付ける |
| F2-4 | major | 確か | minor(下げた) | 500 ms の送り直しが間隔を見ず、maxFramerate を 2 fps 未満(下限は 1/1)にした消費者に 2 fps で送る | schedule.rs の試験: 1 s 間隔で 500 ms に送らず、1 s に Always。due と next_deadline で同じ `max(last+500ms, deadline)` を使う |
| F2-5 | major | 確か | major | cursor-mode=2 を受け、埋め込みで描く。SPA_META_Cursor がないので、OBS などはカーソルを消せない(J-517/J-553 の開いた項)。Codex の当座案(NotSupported で断る)は採らない。xdp-gnome は metadata を常に広告するので、OBS や libwebrtc のキャプチャが全部失敗する | L2: Metadata のキャストは encode に cursor=false、FrameMeta にカーソルの位置・hotspot・絵。本物の PipeWire の L2 で testing::Reader が cursor のメタを読む。meta_params に Cursor を足し、spa_fill で書く |
| F2-6 | major | 確か | major | RecordWindow は成功するが、start_cast が窓をすべて断り Start が失敗する。portal で窓を選ぶと必ず失敗し、モニタと窓のセッションは全体が閉じる。C3 の源は入っている(J-518/J-553)。当座の早い拒否は利用者には違いがないので採らない | `casts_of_windows_and_of_no_output_are_refused` を分け、窓のキャストの L2(ノードと窓の大きさのフレーム、最小化、破棄で終わる、大きさの変化で再交渉、モニタと窓)を赤から足す。C3 の OffscreenCapture に cast の encode を足す。nested_xdp_gnome の e2e |
| F2-7 | major | 確か | major | e2e は主に seq の連続を見る。memfd はどれか 1 フレームの先頭画素が 0 でないことだけ、dmabuf は画素を見ず、`\|\| dmabuf` で大きさの条件が常に真。P1 は seq だけ。spa_fill が unsafe で書く damage、transform、pts を本物の PipeWire で読み返す試験がない | ReadFrame に pts、damage、transform、画素の標本を足す。e2e で pts が増え続けること、transform、damage が動く領域を覆うこと、画素の標本が 2 種以上あることを assert する。LINEAR だけの dmabuf の回も足す。赤はコピーでの mutation で見る |
| F2-8 | major | 確か | minor(下げた) | ロストの試験の fake の renegotiate は数えるだけで、本物の PipeWire が EnumFormat の更新にどう応じるかを示さない。ただし GBM の dmabuf と memfd はデバイスを持たず新しいデバイスが import し直すので、作り直しは要らない。Codex の回復の相は過剰で採らない。docs の「作り直す」が言い過ぎ | pipewire_tests.rs: 本物の PipeWire でロスト→再交渉の後も読み手が終わらず、seq が抜けず、buffers の台帳が合う赤。観測した振る舞いを renegotiate の doc、CastSink の doc、m3-plan P5 に書く |

| ID | 結果 | 赤から緑にした試験 |
|---|---|---|
| F2-5 | **直した**。koke-pipewire に `cursor`(`CursorMeta`、`CursorBitmap`、`CURSOR_SIZE_MAX` = 384)。メタデータのストリームだけに `SPA_META_Cursor` を出し(Mutter と同じ大きさ)、`spa_fill::write_cursor` が header、bitmap の header、RGBA の画素を書く(何が入るかは純粋な `cursor_layout`)。メタデータのキャストはカーソルなしで encode し、`CastCursor` がカーソルのセッションの絵をキャストのオフスクリーンに描いて memfd に ABGR8888 で読み戻す。絵は変わった後の最初のフレームだけ、位置は毎フレーム(源の外は id 0)(J-613–J-617) | kp の L0 `a_bitmap_is_carried_when_its_pixels_are_its_rows_and_it_is_not_too_large`、`a_cursor_stream_carries_the_cursor_with_an_image_of_up_to_384_pixels`、`the_cursor_metadata_holds_the_position_the_hotspot_and_a_changed_image`。L2 `a_metadata_cast_tells_the_cursor_beside_frames_without_it`、専用の PipeWire の L2 `a_metadata_cast_tells_the_consumer_the_cursor_on_a_private_pipewire`。L3 `app::headless::gpu_tests::a_metadata_cast_tells_the_cursors_image_as_rgba`(実装の後に書いた) |
| F2-6 | **直した**。`RecordWindow` の id を `SourceKey::Toplevel` に引き、窓のフレームを C3 のオフスクリーンで描く(`cast_offscreen_captures`、間隔の歩み、変化の門)。隠れた窓と最小化した窓も流れる。スケールは始めで固定、大きさの変化は debounce で出し直す。窓が消えればキャストを終える。`capture_interval` がキャストも数える(J-609–J-612) | L2 `casts_of_no_output_and_of_no_window_are_refused`(前の試験を分けた)、`a_window_cast_streams_the_windows_frames`、`a_hidden_or_minimized_window_is_cast_and_paced_by_its_cast`、`a_window_cast_ends_when_its_window_goes`、`a_window_cast_follows_the_windows_size`、`a_monitor_and_a_window_cast_both_start`。e2e の煙 `screencast::headless_mutter_window_screencast`、全部の段 `nested_xdp_gnome::nested_xdp_gnome_window_cast` |
| F2-7 | **直した**。`testing::Reader` が pts、damage、transform、カーソルのメタを safe な `find_meta` で読み、画素を格子で標本にする(約 1024 点まで)。e2e は pts の増加、transform、damage がフレームの中にあり空でないフレームがあること、変わった標本がどれも damage の中にあること、標本が 2 種以上を断言し、LINEAR だけの dmabuf の回を足した。`nested_xdpw` も大きさと標本を見る(J-620–J-622) | kp の L0 `the_frames_carry_a_header_their_damage_and_their_transform`、`a_changed_sample_is_covered_by_damage_that_holds_it`、専用の PipeWire の L2 `a_cast_streams_to_a_linked_consumer_without_gaps_on_a_private_pipewire`。写しの mutation(damage を書かない、transform と pts を固定、カーソルを書かない、キャストの歩みを数えない)でそれぞれ赤 |
| F2-7 の続き(製品の不具合) | **直した**。DONT_FIXATE なら修飾子が 1 つでも producer が決めて出し直す。memfd と LINEAR の dmabuf に `SPA_DATA_FLAG_MAPPABLE`(J-618、J-619) | kp の L0 `a_choice_of_one_modifier_is_fixed_by_the_producer_too`、`linear_memory_is_said_to_be_mappable`。LINEAR だけの e2e の回が赤だった |
| F2-3 | **根は直った**(CP-M3-1b の E1-06 の `Lease { slot, serial }`。serial は clear と世代で戻らないので、clear の前の返却は何も空けない)。部分的な除去の専用の赤は足していない(本物の PipeWire は全部を一度に消す) | E1-06 の L0 |
| F2-1、F2-2、F2-4、F2-8 | 後に回した(5 章) | — |

### 3.3 F3(portal の面と e2e)

仕分けの注: Codex は exit 0 で終わり、出力も最後までそろっていた(gpt-6.1-sol、230,380 tokens)。stderr の終わりはレビュー本文の写しだけ。5 件すべてを 3bec7fa のコード(git show)で確かめ、5 件とも「確か」と判定した。cp-m3-1b の results.json(E1〜E3)と重なるものはない(E2-3 は D-Bus 呼び出しの期限の話で、#5 とは別)。重大度は #4 を major のまま残し、#1、#2、#3、#5 は minor に下げた。#1 は競合の窓がミリ秒単位で、困るのは前のユーザーマネージャーで portal が生きていたときだけ。#2 は既定ではない設定で、m3-plan P7 の「残り」にすでに載っている。#3 は要求からの 1〜2 フレームのあいだに出力が変わる競合で、落ちることはない(範囲の検査があるので、黒か別の行の画素になるだけ)。#5 は L2(app/sleep/tests.rs)が settle と期限の論理を押さえていて、穴は e2e の冒頭コメントの言い過ぎと、calloop タイマの配線だけ。#4 は J-551 が「CP-M3-2 の答えが違えば」見直すとしていた点で、完了条件 2.2 の 3(e2e で各 3 回)を満たしていない。

| ID | Codex の重大度 | 判定の重大度 | 判定 | 要点 | 直し方（要約） |
|---|---|---|---|---|---|
| F3-01 | major | minor（下げた） | 確か | `--no-block stop` の直後に待っているサービスを放すので、起動直後の portal 要求が止まりかけの古い portal に届きうる | 停止をメイン以外で待ち、完了の知らせで start_waiting_services を呼ぶ。L2 で『停止が終わるまで起動しない』を先に赤にする。J-541 の S7 前の確認と一緒に扱える |
| F3-02 | major | minor（下げた） | 確か | mutter=false でも logind が有効なら即座に Ready が来て、import 済みの kokeWM がユーザーの portal を止める（P7 の『残り』に既知） | 起動し直すかを start_services で決めて持つ。L2 で mutter=false・logind=true のとき stop_units が 0 回であることを先に赤にする |
| F3-03 | major | minor（下げた） | 確か | Screenshot の途中で出力の mode、scale、transform が変わると、古い frame と新しい画像を組み合わせ、ずれた PNG を成功として返す | progress で frame の変化を、write で image.size を検査して Err にする。screenshot/tests.rs で先に赤を見る |
| F3-04 | major | major | 確か | restore token の e2e が、アプリの再接続、permission store の読み直し、各 3 回を試していない（2.2 の 3 と J-551） | App の再接続 3 回、kokewm の起こし直し 3 回、1 回は permission store も終わらせる。DB を消す改変で赤を一度見る |
| F3-05 | major | minor（下げた） | 確か | logind の e2e のコメントが『2 秒以内、出力が消えてから』を言い過ぎている。nested は無条件で settle するので区別できない（論理は L2 が押さえている） | コメントを直し、準備完了のログを断言する。タイマの配線の L2 は後で足す |

重複：cp-m3-1b（E1〜E3）とは重ならない。critical はない。ユーザーの判断が要るものもない（F3-01 は、S7 の前に予定されている J-541 の既定の確認と一緒に扱える）。

| ID | 結果 | 赤から緑にした試験 |
|---|---|---|
| F3-04 | **直した**。`nested_portal_restore_token`: 最初のキャスト(ダイアログ)の後、アプリの起こし直し 3 回(新しい `App::connect` で前の回の token から)と kokewm の起こし直し 3 回(`GnomeSession::restart_kokewm`。毎回 xdp-gnome と xdg-desktop-portal を終え、2 回目は permission store も終える)。各回でダイアログなし、モニタのストリーム、次の token。Close の後に Sandbox の `flatpak/db/screencast` が最新の token を持つまで待つ(`expect_kept`)。最後のキャストを seq の抜けなく 30 フレーム以上読む(J-629–J-632) | 全部の段の `nested_xdp_gnome::nested_portal_restore_token`(統合で初めて回した)。赤は probe `target/m3/cp2-fix/red/F3-04/mutation.patch`(2 回目の起こし直しで store を終えた後に DB のファイルを消す。統合で写しの木で回した。7 章) |
| F3-01、F3-02、F3-03、F3-05 | 後に回した(5 章) | — |

## 4. 直しの波

作業者の決まりは CP-M3-1b の記録の 4 章と同じ。ignored の e2e は統合の `check-gpu.sh --tier full` のほかで回さない。

- **基**: 3bec7fa。worktree は `target/wt-cp2-{F1,F2,F3}`。差分は `target/m3/cp2-fix/{F1,F2,F3}.patch`。
- **判断の番号**: F1 と F3 は J-559 から、F2 は J-570 から振った。統合が 18 章で CP-M3-1b の束と一緒に振り直した(J-633)。

| 束 | 指摘 | 結果 | 見直し |
|---|---|---|---|
| F1 | F1-01、F1-02、F1-06 | 3 つとも直した。10 ファイル、+250/−39。作業木の門: `check.sh` 0、`check-cs.sh` 0(291)、`check-gpu.sh --tier smoke -p koke-render -p kokewm-core -p kokewm` 0(GPU 2608 通過、e2e の煙 16/16) | 通過。直しなし(J-608) |
| F2 | F2-5、F2-6、F2-7 | 3 つとも直し、試験で見えた製品の不具合 2 つも直した。24 ファイル、+2642/−220。作業木の門: `check.sh` 0、`check-gpu.sh -p kokewm-core` 0(2402 通過)、`--tier smoke -p kokewm` 0(17/17) | 受けた。直しなし。`check.sh` を回し直した(J-628) |
| F3 | F3-04 | 直したが、全部の段の試験なので作業木では緑も赤も見ていない。4 ファイル、+126/−33。作業木の門: `check.sh` 0、`check-gpu.sh -p kokewm-core` 0(2394 通過)、`--tier smoke -p kokewm` 0(16/16) | 通過(コードの上では)。直しなし(J-632) |

## 5. 後に回すもの

次の CP を止めないもの。M3 の項目は m3-plan に足さず、ここを正とする。どれも仕分けの「直し方」に赤の試験の形がある。

| ID | 重さ | 扱い | いつ |
|---|---|---|---|
| F1-03 | minor | enter と leave を、絵の矩形と源の交わり(i64)で決める。ADR-010 の追記 C3 の 6 の規則を直す | S7 の後の直しの波(M3 の受け入れの前) |
| F1-04 | minor | hotspot を `Drawn` に持たせ、配送で送ってから success。hotspot の変化を強制の理由に(E1-04 の transform はもう `Drawn` に乗る) | 同上 |
| F1-05 | minor | `shows_at` を Pacer で分ける(Capture と Fallback は now)。ADR-019 と ADR-010 に書き足す | 同上 |
| F1-07 | minor | debug capture の path を `Drawn` に運び、配送で更新する | 同上 |
| F2-1 | minor | `fixed` を (w, h, fourcc, modifier) を鍵にする | 同上 |
| F2-2 | minor | 多面か非零の offset の dmabuf を fixate しない。後で面ごとの size(m3-plan P5 の残り) | 多面の修飾子を使うとき |
| F2-4 | minor | 500 ms の送り直しを間隔と合わせる(`max(last + 500 ms, deadline)`) | S7 の後の直しの波 |
| F2-8 | minor | 本物の PipeWire でロスト → 再交渉の後も読み手が終わらず seq が抜けない試験と、renegotiate、CastSink、m3-plan P5 の文 | 同上 |
| F3-01 | minor | 停止をメインの外で待ち、終わりの知らせで待つサービスを放す | J-541 の既定を S7 の前に確かめるとき |
| F3-02 | minor | 起こし直すかを `start_services` で決めて持つ(`mutter=false` で logind だけのとき止めない) | 同上 |
| F3-03 | minor | Screenshot の途中の出力の変化を検査して Err に | S7 の後の直しの波 |
| F3-05 | minor | logind の e2e のコメントを直し、準備完了のログを断言する。タイマの配線の L2 | 同上 |
| 見えないカーソルの bitmap の offset(F2 の見直しの気づき) | — | offset 0、大きさ 0x0 で書く。Mutter はたぶん `sizeof(spa_meta_bitmap)`(確かめていない)。消費者は幅と高さで見るので害はない(J-628) | 消費者が困ったとき |
| 回した出力のカーソルの位置(F2 の気づき) | — | 本物の消費者では確かめていない(J-615) | S7 か、回した出力で OBS を使うとき |
| キャストのカーソルの memfd の台帳(F2 の気づき) | — | 最大 576 KiB を数えない(J-617) | 台帳の漏れの検査が要るとき |
| P6a の窓の撮り(J-553 の残り) | — | 画面の切り抜きのまま。C3 のオフスクリーンに替える | M3 の受け入れの前 |

## 6. ユーザーに決めてほしいこと

なし。Smithay の patch(9–12)は CP-M3-1b の記録の 6 章。

## 7. 統合と門(2026-10-10)

CP-M3-1b の直しの束と一緒に、1 つの統合で合わせた(`docs/design/cp-m3-1b-review.md` の 7 章も同じ文)。

- **当てた順**: 3bec7fa の上に `git apply --3way --binary` で E2、E3(7d05bff から)、E1、F1、F2、F3(3bec7fa から)を 1 つずつ当て、そのたびに stage した。ぶつかりは両方を残して合わせた: E2 は `core/app/census_keys.rs`(波 4 の `capture.offscreens` などのキーと)、`core/app/portal/tests.rs`(波 4 の ScreenCast、Screenshot、ScreenSaver の試験と E2-3 の試験)、ADR-005、020、024、ADR の README、architecture.md、judgment-log.md。E1 は ADR-005 と ADR の README。F1 は judgment-log.md。F2 は ADR-010 と judgment-log.md。F3 は judgment-log.md。E3 はぶつからなかった。束ごとに、当てたファイルが作業木と同じこと(3bec7fa から誰も触れていないファイル)と、patch の足した行がどれも残っていること(両方が触れたファイル)を確かめた(J-634)。
- **判断の番号**: 束が並んで同じ番号を取ったので、judgment-log の 18 章を 1 つにし、E1 の J-559–J-575 を残してほかを束の順に振り直した。作業者の報告と見直しの報告にあって行のなかった判断も行にした(J-633、J-635)。
- **統合の直し**: 統合の全部の段の 1 回目で、F2 の束の `nested_xdp_gnome::nested_xdp_gnome_window_cast`(作業者が回せず、ダイアログのキーを推測した試験。J-623)が `Start` の応答 1(取り消し)で落ちた(`check-gpu-full-1.log`)。窓のダイアログは、モニタのと同じく「Remember this selection」に焦点があり、窓を選ぶまで Share が押せないと読み、キーを Tab(窓の一覧の最初の行へ)、Space(選んで有効に)、Shift+Tab 2 回(Share へ)、Space に替えた(J-636)。全部の段の 2 回目で通った(6.1 秒)。赤は 1 回目の落ち(`check-gpu-full-1.log`)。窓のダイアログのキーごとの写真を撮る探りの回(写しの木で段の一覧を絞る)は、作業の決まりに照らして回さなかった(J-636)。ほかに統合で直したコードはない。
- **門**(本体の作業木、既定の `target/`。ログは git の外の `target/m3/cp2-fix/integ/`): `scripts/check.sh` は直しの前の木で終了コード 0(`check-1.log`。ワークスペースと drm-ffi と e2e の単体の試験 3319 通過、0 失敗、15 無視。fmt、clippy の 2 つの feature の組、check-deps、check-forbidden、check-spdx、Smithay と drm-ffi の patch の逆当て、shellcheck)、最後の木で も終了コード 0(`check-2.log`)。`scripts/check-cs.sh` は終了コード 0(`check-cs-1.log`。xunit 302、Rust の launcher の試験。C# は統合で変えていない)。`scripts/check-gpu.sh --tier full` は 1 回目が終了コード 100(`check-gpu-full-1.log`。GPU の試験 2862 通過、21 飛ばし。e2e 419 通過、16 飛ばし。全部の段の ignored の 9 のうち 5 通過、`nested_xdp_gnome_window_cast` が落ち、fail-fast で残りの 3 は回らなかった)、ダイアログのキーを直した 2 回目が 終了コード 0(GPU の試験 2862 通過、21 飛ばし。e2e 419 通過、16 飛ばし。全部の段の ignored の 9 つ全部通過: 2 つの churn、`nested_device_lost_during_an_ime_restart`、`nested_portal_restore_token`(F3-04 で広げた形の初めての回。kokewm の起動は 4 回)、`nested_xdp_gnome_contract`、`nested_xdp_gnome_window_cast`、`nested_xdpw_screencast`(F2-7 で強めた検査の初めての回)、`headless_mutter_screencast_4k60`(600 秒)、`fixture_xdp_gnome_contract`)(`check-gpu-full-2.log`)。前に `target/locks/no-gpu` はなく、kokewm と kokewm-reap は走っていなかった。デスクトップの指紋は GPU の各回の前後で変わらなかった(`fp-before-1.txt` と `fp-after-1.txt`、`fp-before-2.txt` と `fp-after-2.txt`)。作業木で落ちた `private_services::fixture_private_session_and_system_buses_answer`(E1、E2 の作業木。J-576)は本体の e2e の回でどちらも通った(J-489 と同じく作業木の socket の道の長さ)。F3-04 の赤の probe は、本体のコードに mutation だけを足した写しの作業木で、絞らない `check-gpu.sh --tier full` を回して見た: `nested_portal_restore_token` が `kokewm-restart-2` で「xdp-gnome showed a dialog」で落ちた(git の外の `target/m3/cp2-fix/red/F3-04/integ-full-tier-3.log`。J-637)。長い道の作業木では e2e の前に専用の system bus の試験が落ちたので、短い道の作業木で回し直した(J-638)。その回の指紋も前後で変わらなかった(`fp-before-3.txt`、`fp-after-3.txt`)。
- **作業者が回せなかった試験**: F2 の `nested_xdp_gnome_window_cast` と強めた `nested_xdpw_screencast`、F3 の広げた `nested_portal_restore_token` は、統合の全部の段で初めて回り、どれも通った(window_cast はキーを直した後。J-636)。F3-04 の赤も統合で見た(J-637)。
- **統合の見直し**: 6 つの patch を別の作業木で当て直して比べ、失われたものも二重のものもなかった。`share_window_in_dialog` の doc comment の落ちの理由を推測と書き直し、ADR-010 と judgment-log に注を足した。コメントと文書だけなので `check.sh` だけを回し直した(J-639)。
- **閉じ**: 確かな critical 1 と major 6 は全部直り、統合の門は通った。CP-M3-2 は閉じた。

## 8. 完了しなかった束

なし。F1–F3 はどれも 1 回で終了コード 0 で完了した。
