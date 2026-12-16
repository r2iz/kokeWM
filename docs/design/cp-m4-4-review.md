# CP-M4-4 の Codex の見直し(記録)

- ステータス: 記録(2026-10-15、直しの波と M4 の波 5 の統合の時点)。束 R1–R5 の見直し、仕分け、直しの波(R1–R5 の 5 つの束)、統合(M4 の波 5 と一緒に、bdf5e81 の上)と門まで。
- 範囲: ブランチ `m3` の 0b1b046..bdf5e81(M4 の波 4 と CP-M4-3 の直し: V8、E2、E3、E4 の残り、E5、E9、E11、E12、E13、E16–E19、Q1–Q3)。
- 元の記録(どれも git の外。ここには要点と ID だけを書き、Codex の答えそのものは写さない): Codex の答え `target/codex-review/cp-m4-4/R<n>.md`(と `.err`、`.exit`)、その仕分け(統合の指示に写したもの)、直しの作業者と見直しの報告(統合の指示)、赤の記録(`target/m4/cp4-fix/red/<ID>/`)、patch(`target/m4/cp4-fix/R<n>.patch`)、門のログ(`target/m4/cp4-fix/R<n>-logs/`)。
- 判断: `docs/design/judgment-log.md` の 24 章(R1 は 24.1 の J-1217–J-1224、R2 は 24.2 の J-1225–J-1231、R3 は 24.3 の J-1232–J-1236、R4 は 24.4 の J-1237–J-1239、R5 は 24.5 の J-1240–J-1248、統合は 24.10 の J-1321 から)。
- 略: `core/` = `crates/kokewm-core/src/`。判定と重さの言葉は M2 の記録(`docs/design/m2-codex-review.md` の 4 章)と同じ。

## 0. 要約

- **回した**: R1–R5 の 5 つの束。5 つとも終了コード 0 で、1 回で完了した(再試行なし)。Codex は読むだけで、ビルド、試験、GPU の操作は何もしていない。
- **指摘**: Codex は 26 件(critical 0、major 24、minor 2)。仕分けの後は major 10、minor 16。判定は 24 件が確か、2 件が重複(R1-5 は J-1214 / J-1100 の開いた項、R3-5 は CP-M4-3 の Q3-4)。取り下げはない。
- **確かな major**(10 件): R1-1(網の道が滑りと crossfade の `drawn` と wrot の回転を捨てる)、R1-5(重複。squeezimize と wobbly が重い効果の門を通らない)、R2-1(クライアントの最大化と fullscreen が規則の trigger `STATE` を見ない)、R2-2(即時の置き場でも走っている crossfade と待つ種が残る)、R2-3(grid の Center の最大化から slot へ移した窓を元へ戻せない)、R3-1(IME の grab が取った Alt や持ち替えた Alt の離しが switcher に届かず、開いたまま残る)、R4-1(デバイスロストで隔離した zoom と fisheye が描き続ける)、R5-1(負荷の第 2 段で tick が 0 に戻り underflow する)、R5-2(DP-2 の「全画面の動画」が 64x48)、R5-4(`effects-run.sh` に trap がない)。**10 件とも閉じた**: R1-5 は M4 の波 5 の GATE(J-1263–J-1278)、ほかは直しの束 R1–R5。
- **minor**(16 件): R4-2 は GATE(J-1269。cube と後処理も submit で数える。J-1210 を閉じた)、R3-5 は MIN の Q3-4(fast-switcher。E13 の switcher は J-1261 の開いた項)で閉じた。残りの 14 件は後に回した(6 章)。
- **今の製品で表に出ていたもの**: R3-1(fcitx5 を常用するので普段の Alt+Tab で起きる)、R1-1(回した窓のドラッグで揺れの間だけ回転が消える、群の切り替えの直後に揺れる窓だけ滑らない)、R2-3(grid の Super+Up → Super+Right → Super+Down)、R2-1(既定の C# のホストは規則を宣言しないので、規則を宣言したポリシーだけ)。R4-1 はロストの後だけ、R5 の 3 件はユーザーの許しの後の負荷と soak の台と台本(まだ一度も回っていない)。

## 1. 束の記録

| 束 | 中身 | モデル | tokens | Codex の重さ(critical / major / minor) | 仕分けの後 | 判定(確か / 推測 / 取り下げ / 重複) |
|---|---|---|---|---|---|---|
| R1 | E3、E5(網の要素、squeezimize、wobbly) | gpt-6.1-sol | 201,939 | 0 / 5 / 0(既知 1 を含む) | 0 / 2 / 3 | 4 / 0 / 0 / 1 |
| R2 | E2、E11(zap、ghost、grid の crossfade、写しの予算) | gpt-6.1-sol、medium | 145,173 | 0 / 6 / 0 | 0 / 3 / 3 | 6 / 0 / 0 / 0 |
| R3 | E9、E13(expo、switcher の 2D、縮図) | gpt-6.1-sol | 157,999 | 0 / 4 / 1 | 0 / 1 / 4 | 4 / 0 / 0 / 1 |
| R4 | E16–E19、E12(wrot、annotate、zoom、fisheye、cube) | gpt-6.1-sol、medium | 172,341 | 0 / 3 / 1 | 0 / 1 / 3 | 4 / 0 / 0 / 0 |
| R5 | V8(段 2 の凍結の候補、互換の行列、負荷と soak の台と台本) | gpt-6.1-sol | 169,587 | 0 / 6 / 0 | 0 / 3 / 3 | 6 / 0 / 0 / 0 |
| 計 | — | — | 847,039 | 0 / 24 / 2 | 0 / 10 / 16 | 24 / 0 / 0 / 2 |

## 2. 仕分けの規則

CP-M4-3 の記録(`docs/design/cp-m4-3-review.md`)の 2 章と同じ。どの指摘も bdf5e81 のコード(`git show bdf5e81:<path>`)で機構を確かめた。重さは今の製品で届くか、起きる時間の窓と見え方で決めた。計画が意図して後に回したものは、確かでも重複として数えた(R1-5 = J-1214、R3-5 = Q3-4)。R4-2 は J-1210 が CP-M4-4 で行うと決めていた項目だが、Codex がその理由(「1 フレーム遅れるだけ」)の誤りを示したので、新しい指摘として数えた。cp-m4-1/2/3 の見直しと、m4-plan の 2026-10-14 の統合の記録の残りに重なる指摘はほかにない。ユーザーが決めたことを変える直しはない(user_decision に当たるものはない)。

## 3. 各束の仕分けの表

### 3.1 R1(E3 squeezimize、E5 wobbly、網の要素)

Codex は exit 0 で完了した(gpt-6.1-sol、201,939 トークン、読むだけ。答えの末尾に異常終了の跡はない)。指摘は major 4 件と既知の major 1 件(critical 0)。5 件とも bdf5e81 のコードで機構を確かめた。仕分けの後は major 2(R1-1、R1-5)、minor 3(R1-2、R1-3、R1-4)。判定は確か 4、重複 1(R1-5 = J-1214 / J-1100。m4-plan の 2026-10-14 の統合の記録の「残り」の先頭)。cp-m4-1/2/3 との重複はない(R1-3 は K2-2 の直し J-1099 の続きだが別の欠陥: J-1099 は捨てを直し、次のフレームを求める条件は直していない)。

| ID | Codex | 判定 | 重さ | 要点 | 直し(試験を先に) | ユーザー判断 |
|---|---|---|---|---|---|---|
| R1-1 | major | 確か | major(そのまま) | 網の道(mesh_window_elements、mesh_shape、box_map)は visual.rest と網だけで描き、slide と crossfade の drawn、wrot の rotation を捨てる。回した窓のドラッグで揺れの間だけ回転が消え、放した直後の群の切り替えで揺れる窓だけ滑らず残って消える。どれも既定で届く | L2: 回した窓の揺れの網の 4 隅が effect_map で写した点と一致、放した直後の slide の途中で網が offset だけ動く、回した窓の squeeze。直し: effect_map を網の後に合成(Bezier は制御点を写す、Squeeze は MeshEffect に map を持たせ Squeeze::onto に畳む)、SSD は box_map(..).then(&map)、mesh_bounds も drawn と rotation を含める | 不要 |
| R1-2 | major | 確か | minor(下げた) | squeeze の lead が [0, 1] の外の v をそのまま使い、枠の外の部分(CSD の影、層の popup)が t → 0 で恒等にならず t = 1 で行き先に届かない(v = 1.1 で始まりから 6.9% 狭い)。跳ぶのは枠の外の薄い行の数 px が 1 フレーム | koke-render の L0: part.v = [−0.2, 1.2] で t = 0 が from の外挿、t = 1 が to の外挿。直し: lead だけ clamp(0, 1)、CPU と mesh.vert の両方、SPIR-V を作り直す | 不要 |
| R1-3 | major | 確か | minor(下げた) | 掴みの蹴りは速度だけなので、最初のフレームの target が掴みの格子点以前だと sample は恒等で moving が立たず、再描画が止まる。落ちるのは掴みの小さな揺れだけで、次のポインタの動きで戻る。起きるのは target が掴みから 4.17 ms 以内のとき | fx の L0: 掴み 100.5 ms、放し 101 ms、sample(101 ms) は網なしで needs_frame が真、105 ms で網あり。直し: Wobbly::moves_after(t)(未静止か、floor(t) 以後の held に静止と違う位置)を足し、moving に入れる | 不要 |
| R1-4 | major | 確か | minor(下げた) | 層の golden は白に白で、参照は surface ごとの白なので、GPU が親だけを sample しても通る。revision の試験は手の値で、実際の更新から revision と damage に届くことを見ない。コードの道に欠陥は見つからず、試験の穴 | 赤い親と半透明の青い子、参照は素の層を合成してから曲げる。子だけ変えて revision、commit、damage、画素が変わり、同じ中身なら damage が空。直しは試験の強化だけ | 不要 |
| R1-5 | major(既知) | 重複 | major(そのまま) | squeezimize と wobbly が重い効果の門(admit、使用の報告、予算で戻す)を通らない。J-1214 / J-1100 の開いた項で、m4-plan の 2026-10-14 の統合の記録の「残り」の先頭 | J-1214 の予定どおり: L2 で隔離された最小化は AtOnce、ドラッグは網なし、網と層の submit で使用が 1 回ずつ、予算で戻された網は解除。印のない試験のセッションは bypass の印に。expo、switcher と同じ波で | 不要 |

### 3.2 R2(E2、E11。zap、ghost、grid の crossfade)

Codex は exit 0 で終わった(gpt-6.1-sol、medium、145,173 トークン、再試行なし)。重さは major 6、critical 0、minor 0。6 件とも bdf5e81 のコードで機構を確かめ、どれも確かとした。ただし R2-1 は範囲を直した: ポリシーの Place や SetState に遷移がないとき規則を見ないのは ADR-022 の凍結の表どおり(大きさの状態(ポリシー)の行は「命令 → — → 即時」)で、Codex の示した直しをそのまま当てると凍結の表を破る。本当の穴はクライアントの最大化と fullscreen の求め(trigger STATE の行)が規則をまったく見ないこと。major のまま残したのは R2-1、R2-2、R2-3。R2-4 は Q3-3(滑りの途中で閉じた ghost)と同じ種類で 300 ms の窓の中の一時的な跳び、R2-5 は 300 ms 以内の再配置で中身が一瞬切り替わるだけで直すには新しい描画の道が要り、R2-6 は J-1114 として記録済みのずれで窓のキャプチャと重なったときだけ起き試用の証明には影響しないので、minor に下げた。ただし J-1114 の根拠(「保守的に戻す」)は誤りで、実際には計測が抜ける側に倒れる。

| ID | Codex | 判定 | 重さ | 要点 | 直し(試験を先に) | ユーザー判断 |
|---|---|---|---|---|---|---|
| R2-1 | major | 確か(範囲を直した) | major(そのまま) | trigger STATE の規則がどこでも見られない。Codex が挙げたポリシーの遷移なしの Place/SetState とスナップは、凍結の表(ADR-022)どおり規則を見ない。本当の穴はクライアントの最大化と fullscreen の求めで、client_set_mode → set_mode_on → seed_crossfade が take(Resize)=None で冒頭で戻る。J-156 (b) の行に実装がない | L2: STATE→CROSSFADE の規則でクライアントの最大化が crossfade する。明示の NONE の規則は即時。同じ規則があってもポリシーの遷移なしの Place/SetState とスナップは即時(凍結の表を守る)。直し: client_set_mode で change_mode の前に transition_by_rules(State, id) を transitions.choose(Resize(id), …) に入れる。J-1131(使わない種)の見直しの条件に当たることを記録する | 不要 |
| R2-2 | major | 確か | major(そのまま) | 即時の配置(NONE、別の効果、門の断り、選びなし)でも、走っている crossfade と待っている種が残る。進み 0.5 で x=200 へ即時に配置すると、x=100 に描かれて混合も続く。Q2-1 と同じ形 | L0: end_crossfade で rest の恒等と旧画像の解放。落とした種は start で何も始めない。L2: 走っている途中と種だけの待ちの両方から NONE の Place、解放の後 drawn==rest、スナップショット 0。直し: Fx::end_crossfade(change の後に forget)。種を作らない道では待っている種を落とし、crossfade_placed は種がなければ end_crossfade を呼ぶ(解放の時に終える。決定 6) | 不要 |
| R2-3 | major | 確か | major(そのまま) | Grid: Normal A → Super+Up → Super+Right → Super+Down で A に戻れない。Center の分岐が _before の保存より前にあり、Rust の restore は Normal への変更で消費される | xunit GridTests: A→Center→Right→Restore で Place(A)。A→Center→Restore→手で B→Left→Restore で Place(B)。直し: Center の前で Normal なら _before.TryAdd。Center で足した記録は、間に slot がなければ Restore(Maximized) で消す(_fromCenter の印) | 不要 |
| R2-4 | major | 確か | minor(下げた) | crossfade の途中で閉じると、ghost が補間の位置でなく rest から始まる。中身も素の surface。Q3-3(滑りの途中の close)と同じ種類で、300 ms の窓の中の一時的な跳び(経路が別なので重複ではない) | 後に回す(Q3-3 と一緒)。L0: crossfade の途中の close で、窓と ghost の drawn が等しい。直し: Fx::close で crossfades.sample の drawn を frame/area に写してから forget。Q3-3 の slides.offset と 1 つの関数にまとめる | 不要 |
| R2-5 | major | 確か | minor(下げた) | crossfade の途中の再配置は位置だけを続け、old を今の素の surface から取り直す。半分見えていた旧中身が一瞬で消える。300 ms 以内の連打だけで、持続しない。直すには混合を画像に固定する新しいパスが要る | 後に回し、judgment-log に記録する。作るときは L3 で、切り替え直前と直後の画素を CPU の参照と照らす。API の案は queue_crossfade_snapshot と start_crossfade_from(R2-4 の中身もこの道で直す) | 不要 |
| R2-6 | major | 確か | minor(下げた) | キャプチャの submit が先に写しを記録すると、Snapshot の時間が見張りに入らず、帰属は後の出力のフレームに付く。J-1114 の既知のずれだが、根拠の「保守的に戻す」は誤り(数え漏れの側に倒れる)。窓のキャプチャと重なるときだけ起き、実測 約 0.1 ms(予算 0.6)。試用の証明は誤らない | 後に回し、J-1114 の根拠と条件を改める。直すときは、L0 で「キュー → capture C が引き取る → F は持たない」と、C の Snapshot の時間が窓に入ること。直し: キャプチャの submit で effects_capture_submitted(point)、完了の時刻をデバイス全体の Submission として budget に渡す | 不要 |

計: Codex 0 / 6 / 0 → 仕分けの後 0 / 3 / 3(critical / major / minor)。判定は確か 6、推測 0、取り下げ 0、重複 0。

### 3.3 R3(E9、E13。expo、switcher の 2D、縮図)

Codex は exit 0 で終わった(gpt-6.1-sol、157,999 トークン、読むだけ、HEAD = bdf5e81)。指摘は 5 件(critical 0、major 4、minor 1)。5 件とも `git show bdf5e81:<path>` で確かめた。仕分けの後は確かな major 1(R3-1: IME の keyboard grab が効いている間の Alt+Tab と Alt+Esc、または左右の Alt の持ち替え)。R3-2、R3-3、R3-4 は確かだが minor に下げた(どれも稀か試験の穴だけで、Escape か開き直しで戻る)。R3-5 は CP-M4-3 の Q3-4(minor)と重複。R3-5 のほかに、この CP のほかの束(R1、R2、R4)、CP-M4-1/2/3 の見直し、m4-plan の 2026-10-14 の統合の記録の開いた項(重い効果の門、J-1214 のポリシーの巡回、`nested_expo_pick`、J-1163 の予算)と重なるものはない。R3-1 は同じ `to_mode` の道を通る fast-switcher(E14)にも効く。

| ID | Codex | 判定 | 重さ | 要点 | 扱い |
|---|---|---|---|---|---|
| R3-1 | major | 確か | major | IME の keyboard grab が Alt の押下を取った場合、Alt の離しはモードに届かない。概観が開いてフォーカスが外れると、`im_released` が Alt を Swallow に変えるため。左右の Alt を持ち替えた場合も、後の Alt の離しが Swallow される。switcher と fast-switcher は開いたまま残り、次のキーで選択が決まり、そのキーは飲み込まれる。fcitx5 を常用するので、普通の使い方で起きる | 直しの波で直す。試験を先に書く: L2 で、IME の grab 中の Alt+Tab と Alt+Esc、左右の Alt の持ち替え。最後の Alt の離しで Inactive になり Activate(SWITCHER) が出ることを確かめる。修正: input.rs の `to_mode` の条件を `route == Overview \|\| (!pressed && cx.overview && !cx.locked)` にする。keys.rs、overview.rs の文書と ADR-017 の M4 追記を直す |
| R3-2 | major | 確か | minor(下げた) | expo と switcher は開いた時の出力の area を持ち続ける。`outputs_changed` には概観への知らせがない。出力の大きさ、位置、scale が開いている間に変わると、格子と列がずれ、画面の外に出ることもある。起きるのは稀で、Escape と開き直しで戻る | `End::OutputChanged` を足し、変わった出力が概観の出力なら終わらせる。L2: Opening と Active の間に位置、大きさ、scale を変える。別の出力だけが変わった場合は終わらない |
| R3-3 | major | 確か | minor(下げた) | `Expo.grid` は開いた時の写しで、DeclareGroups を知らない。選ぶ前は `switching` が空なので、J-1211 の道を通らない。新しい群を選べず、消えた群を求め、群のない窓が複数の古いタイルに出る。拒否されれば zoom で戻り、落ちることはない。きっかけ(開いている間の群の宣言)も稀 | `Grid: PartialEq` と `End::GroupsChanged` を足し、宣言の後に格子が違えば終わらせる。L2: 群の削除と追加、セルの変更、段 1 への移行では終わる。名前だけの変更では終わらない。J-1211 の試験とは分ける |
| R3-4 | major | 確か | minor(下げた) | 縮図の再利用(revision の比較)を試験が確かめていない。定常のフレームでは `.scene` しか見ていない。「いつも描き直す」と「いつも使い回す」の変異が生き残る。実装は読んだ限り正しいので、試験の穴 | gpu_tests.rs に足す: 変わらないフレームで Layer と MipGen が None。shm を別の色に更新したら両方が Some で、縮図の画素が新しい色。群のない窓の写しは 1 回だけ。変異は写しでだけ見る |
| R3-5 | minor | 重複(CP-M4-3 Q3-4) | minor | `Round` が固定のままで、消えた候補を巡り、選ぶ。E13 では列の中央が空になる。fast-switcher と共通の根で、新しい原因ではない | Q3-4 の直しにまとめる。`Round::retain` を足す。E13 では開いた時と同じ `on_output` で絞る。空なら cancel、位置が変われば `slide_to` |

計: Codex 0 / 4 / 1 → 仕分けの後 0 / 1 / 4。判定は確か 4、重複 1、取り下げ 0。

### 3.4 R4(E16–E19、E12。wrot、annotate、zoom、fisheye、cube)

Codex は正常に終了した(exit 0、gpt-6.1-sol、medium、172,341 トークン)。指摘は 4 件(major 3、minor 1)。すべて bdf5e81 のコードで確かめた。4 件とも主張は事実だが、R4-2 と R4-3 は影響の範囲から minor に下げた。cp-m4-1/2/3 の見直しにも、m4-plan の 2026-10-14 の統合の記録の残りにも同じ指摘はない。ただし R4-2 の直し(cube と Post を EffectUses に移す)は J-1210 が CP-M4-4 で行うとすでに決めていた。Codex はその判断の理由「1 フレーム遅れるだけ」が不正確だと示した。

| ID | Codex | 判定 | 重さ | 要旨 | 対応 |
|---|---|---|---|---|---|
| R4-1 | major | 確か | major | ロスト(注入または Rebuild)で zoom と fisheye を隔離しても、fx の Zoom と Lens の段が残り、新しいデバイスで warp を描き続ける。zoom はホイールで admission を通らずに続けられる(ADR-027 決定 13 に反する) | 試験を先に書く: zoom と fisheye の L2(印は tempdir、ロスト → Quarantined、warp が None、再開始を断る)。直し: Effects::is_withdrawn(予算の戻し、または隔離)を足し、scene_post の is_reverted の枝をそれに替える(levels を即時に休みの値へ戻し、印は ENDING の間だけ残す) |
| R4-2 | major | 確か(J-1210 が CP-M4-4 へ回した項目。理由が不正確と分かった) | minor(下げた) | 落ち着いたフレームの Post と cube の帰属を、submit の記録ではなく現在の Posts.drawn と Cube で決めている。in-flight の境目で別の効果に帰属し、効果を終えた後のフレームの使いは落ちる。証明の窓は 10 s、予算の窓は 2 s で半数の超過なので、影響は境目の数フレームに限る | 試験を先に書く: uses の L0(post)、L2(zoom → fisheye の遅い settle、cube を閉じた後の settle)。直し: EffectUses に post を足し、scene_post と scene_cube で submit 側に記録する。settled 側の推定を消す。ロストで台帳を消す。J-1210 を閉じる |
| R4-3 | major | 確か | minor(下げた) | annotate の線は commit が default のまま、cube の背景も commit が固定。設定の読み直しで色だけ変えると damage が出ず、古い色が部分的に残る。ShapeElement の doc の契約に反する | 試験を先に書く: 色だけ違うときに commit が変わる L0(annotate と cube の背景)。直し: commit_of(&shape) と commit_of(&color)。effects の設定が変わったら redraw_moved |
| R4-4 | minor | 確か | minor | zoom と fisheye の中心を global で保持しているため、ポインタが別の出力にある間に原点が動くと、中心が出力内でずれる | L2(原点を動かしても出力内の中心が変わらない)。中心を OutputLogical で保持し、描画のときに global へ戻す。縮んだら clamp |

計: Codex 0 / 3 / 1 → 仕分けの後 0 / 1 / 3。判定は確か 4。

### 3.5 R5(V8。段 2 の凍結の候補、互換の行列、負荷と soak の台と台本)

Codex は exit 0 で終わり(gpt-6.1-sol、169,587 トークン)、major 6 件を出した。6 件すべてを bdf5e81 のコード(headless_effects.rs、effects_verdict.rs、effects-run.sh、kokewm.rs、compatibility.rs、ADR-022、policy.proto、nested_stages.rs、nested_policy.rs、testkit の client.rs、policy/tests/tier2.rs、Cargo.toml の profile)と照らした。6 件とも事実としては確かで、そのうち 3 件を minor に下げた: R5-3(既定の 8 時間の回は正しく判定する)、R5-5(出した段の wire は壊さない。ガードの穴にとどまる)、R5-6(期待するのは最終の状態で、仕様の中間の性質は L2 と既存の output_events() で安く押さえられる)。cp-m4-1/2/3 の見直しにも、CP-M4-4 の R1–R4 にも重複はない(どれも波 4 の V8 で新しく入ったファイル)。3 出力の負荷と soak はまだ一度も回っていない(ユーザーの許しの後)ので、R5-1 と R5-2 は承認を得た最初の回の前に直す価値があった(R5-1 があると負荷の試験は必ず panic する)。Codex の結びの注にある互換の行列の (ii)(`nested_tier2_host_on_tier1_compositor`)は、残りの項目と ADR-022 S13(J-1061)にすでに記録があるので指摘に数えない(M4 の波 5 の E2E が書いた。J-1280)。

| ID | Codex | 判定 | 重さ | 要点 | 直し(試験を先に) |
|---|---|---|---|---|---|
| R5-1 | major | 確か | major | 負荷の第 2 段で tick が 0 に戻り、残った窓の `tick - opened` が underflow して panic する(dev profile なので overflow を検査する)。A/B の判定に届かない | 純粋な churn の予定に、段の境を越える L0 の試験(赤)を足す。Run が持つ続いた時計 `next_tick` にする。saturating_sub は使わない |
| R5-2 | major | 確か | major | DP-2 の全画面の動画が、64x48 の Pattern と 64x48 の damage にすぎない。configure の大きさを読まない | 短い e2e で、fullscreen の configure と、grim の中央と四隅が変わることを見る(赤)。configure の大きさの White と、全域の damage にする。物理の 4K が要るなら viewporter の案を判断に記録する |
| R5-3 | major | 確か | minor(下げた) | --hours 1–2、空の標本、RSS の点 1 つで、soak は何も確かめずに通る。RSS が読めないと 0 になる。既定の 8 h の回は正しい | L0 を 4 本(空、1 h、RSS の点 1 つ、8 h)。late が空、RSS の点が 2 未満なら失敗にする。rss_kib を expect にする。短い回は「8 時間に満たない」と記録する |
| R5-4 | major | 確か | major | effects-run.sh に trap がない。SIGTERM や SIGINT で台本だけが終わり、nextest と自分の process group にいる kokewm が残る。指紋の比べと記録も走らない | 偽の GPU コマンドの木で、SIGTERM の後に子が全部消え、指紋の比べが 1 回だけ走ることを見る(赤)。capped.sh に `--unit` を足して名前の付いた scope にし、INT/TERM で `systemctl --user stop`、EXIT で比べと写しをする。systemd がなければ 75 |
| R5-5 | major | 確か | minor(下げた) | 互換の試験が reserved を見ない。ADR-022 決定 1 の「範囲が縮むのは新しいフィールドが入るときだけ」が確かめられず、`reserved 100 to 199;` を消しても通る。出した段の wire は壊れない | 赤: reserved の行を消す、100–101 を空けたまま縮める。緑: 100–101 にフィールドを足して縮める。Shapes に reserved の番号を持たせて比べる。ADR の S12 に reserved を足す |
| R5-6 | major | 確か | minor(下げた) | 段 2→1→2 の e2e と L2 は最終の状態だけを見る。差し替えの途中(FloatingPolicy の番)で隠れた窓が見えても通る(ADR-022 は「隠れたまま」と書く) | L2 でホストの drop の直後にも shown を確かめる。e2e は今の output_events() の数が kill の前後で変わらないことを確かめる。写しの作業木の mutation で赤を見る |

計: Codex 0 / 6 / 0 → 仕分けの後 0 / 3 / 3。判定は確か 6。

## 4. 直し(試験を先に)

どれも bdf5e81 の上の作業木で、赤を先に見てから直し、見直しの作業者が受け入れた(R2 は見直しが R2-3 の後退を 1 つ見つけて試験を先に直した)。

- **R1-1**(束 R1。J-1217–J-1224): 窓の置き(中心での拡大、移動、回転)を `VisualState::placement()`(論理)の 1 つの定義にし、`scene::effect_map` はそれを出力の物理へ挟んで写す。`MeshEffect` は `map` を持ち、`surface()` が koke-render の `MeshSurface::part(..).mapped(..)` で畳む(Bezier は制御点、squeeze は `onto`)。SSD は `box_map(frame, corner_box).then(&map)`、単色の surface は回さずに滑りと拡大だけ(J-1220)、squeeze の行き先は `map` の逆で写してから置く(出力の上の行き先に入る。J-1219)、`Fx::mesh_bounds` は置きの下の外接、`Fx::grab` は掴む点を置きの逆で枠へ写す(J-1221)。試験: L2 `a_turned_window_wobbles_turned`(本当の Super+左ボタンのドラッグ)、`a_turned_decorated_window_wobbles_with_its_decoration_turned`、`a_wobbling_window_slides_with_its_group`、`a_turned_window_squeezes_turned`、L0 `a_turned_window_is_grabbed_where_it_is_drawn_under_the_pointer`、`frame_ops` の網の試験の 8 つの transform。赤は `target/m4/cp4-fix/red/R1-1/`。
- **R2-1、R2-2、R2-3**(束 R2。J-1225–J-1231): `State::client_set_mode`(`client_leave_mode` も)はモードを変える前にポリシーの規則を trigger `STATE` で引く(ポリシーの Place / SetState とスナップは凍結の表どおり見ない)。即時の置き場は `Fx::place_at_once(id, now)` で待つ種を捨て、走っている crossfade には印を付けて窓のトランザクションの放しで終える(仕分けの字どおりの `end_crossfade` では grid の最大化からの slot の束が自分の crossfade を終えてしまうため。J-1225)。SDK の `Grid` は Center の最大化の前の置き場を覚え(`_maximizedFrom`)、grid によらずに終わった最大化は次の `Put` / `Restore` で忘れる(見直しの直し、J-1231)。試験: L0 `a_place_at_once_during_a_crossfade_ends_it_at_its_release`、`a_place_at_once_drops_the_seed_that_waits`、`the_later_places_of_one_release_keep_the_crossfade`、GPU の L2 `a_client_maximize_crossfades_by_the_state_rule_on_the_gpu`、`a_place_at_once_ends_the_crossfade_on_the_gpu`、`a_policy_place_without_transition_ignores_the_state_rule_on_the_gpu`、`a_slot_from_a_maximize_crossfades_to_the_slot_on_the_gpu`、xunit `AWindowMaximizedThenPutIntoASlotGoesBackWhereItWasBefore`、`AMaximizeRestoredForgetsThePlaceItRemembered`、`AMaximizeEndedWithoutTheGridForgetsThePlaceItRemembered`。赤は `target/m4/cp4-fix/red/R2-*`、`R2-review`。
- **R3-1**(束 R3。J-1232–J-1236): app の `key()` は、モードが鍵を持つ間(lock でない)のどの release もモードに知らせる(届け先は変えない。J-881 を広げた)。試験: L2 `letting_go_of_an_alt_the_input_method_took_chooses_in_the_switcher`、`..._in_the_fast_switcher`、`alt_handed_to_the_other_alt_key_holds_the_switcher_until_it_goes_up`。赤は `target/m4/cp4-fix/red/R3-1/`。
- **R4-1**(束 R4。J-1237–J-1239): `Effects::is_withdrawn(effect)`(予算が戻した、または試用が隔離した)を `scene_post` が引き、levels を休みに戻す(印は ENDING の間だけ残る)。休みに戻るので、次の Super+ホイールと Ctrl+Super+F は admit を通り、隔離が断る。試験: L2 `zoom::l2_tests::a_device_loss_quarantines_the_zoom_and_the_output_is_as_it_is_again`、`fisheye::l2_tests::a_device_loss_quarantines_the_fisheye_and_the_output_is_as_it_is_again`。赤は `target/m4/cp4-fix/red/R4-1/`。
- **R5-1、R5-2、R5-4**(束 R5。J-1240–J-1248): churn の予定を純粋な `ChurnPlan`(段をまたいで `next_tick` を持つ)にした。動画は configure の大きさ(DP-2 の論理 2560x1440)の不透明な buffer を、testkit の新しい `TestClient::fill` で毎 tick 丸ごと描き直し、tick は 16 ms ごとの期限(`TickPace`)で回す。`capped.sh --unit NAME` が名の付いた scope を作り、`effects-run.sh` は INT / TERM / HUP の trap で scope ごと止め、EXIT の trap で指紋の比べと記録の写しを 1 回だけ行う(systemd のユーザーのマネージャがなければ 75)。試験: L0 `the_churn_keeps_its_times_across_the_phases`、`TickPace` の L0、e2e `headless_effects_video_covers_dp2`(無視しない)、`effects_run_script::a_stopped_run_ends_its_whole_tree_and_closes_its_record`、`a_run_without_systemds_user_manager_is_refused`。赤は `target/m4/cp4-fix/red/R5-*`。
- **R1-5 と R4-2**(M4 の波 5 の GATE。J-1263–J-1278): squeezimize、wobbly、expo、switcher も `State::admit_heavy` を通り、どの重い効果もそれを描いたシーンの submit で数える(cube と後処理も。J-1210 を閉じた)。m4-plan の追記と ADR-027 の追記「M4 の波 5 の GATE」。
- **R3-5**(M4 の波 5 の MIN の Q3-4。J-1260、J-1261): fast-switcher の `Round::retain`。E13 の switcher は開いた項(J-1261)。

## 5. 統合と門

M4 の波 5(MIN、GATE、E2E、S8)と同じ統合で、bdf5e81 の上に当てた(当てた順は R1、R2、R3、R4、R5、MIN、GATE、E2E、S8。衝突の解き方は judgment-log 24.10 と m4-plan の 2026-10-15 の追記)。束どうしの組み合わせで直したもの: GATE の印が R1 の turned の L2 の wobbly と squeeze を断る(印の bypass を足した。J-1324)と e2e `nested_expo_pick` の expo を断る(`--debug-no-trial-markers`。J-1326)、R4 が消した `Effects::is_reverted` を GATE の試験が使っていた(`is_withdrawn` へ。J-1323)、R5 の止める trap と S8 の記録の `build-id` / `held-packages.txt` / `result` を 1 つの台本にした(止めた回の `result` は `stopped (SIGNAME)`。J-1325)。門の結果は judgment-log の J-1328 と m4-plan の 2026-10-15 の統合の追記にまとめた。全部の段の e2e で `private_services::fixture_private_pipewire_links_two_nodes_without_a_session_manager` が 1 回落ち、回し直しで通った(時々の落ち。J-1327)。GATE と MIN が時々の落ちとした `mesh_gpu_tests::a_window_of_two_surfaces_wobbles_as_its_layer_on_the_gpu` は統合の GPU の門で通った。

## 6. 後に回したものと開いた項

- **minor**(直さずに後に回した。使い手が来た時か M5a の前の minor の波。2026-10-15 の M4 の polish で直した: 7 章): R1-2(squeeze の lead の clamp)、R1-3(掴みの直後の最初のフレームの moving)、R1-4(層の golden と revision の試験の強化)、R2-4(crossfade の途中で閉じた窓の ghost の位置。Q3-3 の滑りのずらしと 1 つの関数に)、R2-5(crossfade の途中の再配置で旧中身が切り替わる。新しい描画の道が要る)、R2-6(キャプチャが先に記録した写しの時間。J-1114 の根拠を改める)、R3-2(開いている間の出力の変化)、R3-3(開いている間の群の宣言)、R3-4(縮図の再利用の試験)、R4-3(annotate の線と cube の背景の色だけの変化の commit)、R4-4(zoom と fisheye の中心を出力の座標で)、R5-3(短い soak の判定。2026-10-15 に CP-M4-R1 の S4-3 の直しで閉じた: 後の標本なし、RSS の点 2 つ未満で失敗、RSS は expect、`verdict.txt` に長さと「8 時間に満たない」)、R5-5(互換の試験の reserved)、R5-6(段 2→1→2 の途中の見え方)。
- **直しの作業者と見直しが残した開いた項**(回した窓の揺れの尾の向き、R1 の squeeze の行き先の外接、R5 の本当の scope のほかは 2026-10-15 の M4 の polish で閉じた: 7 章): J-1222(素の窓の出力の選びは滑りと回転を見ない)、R1 の squeeze の行き先が矩形で回すときは外接、J-1228(J-1131 の見直しの条件: `STATE → CROSSFADE` の規則で fullscreen が使わない種を取る)、手のドラッグと `unsnap` は `seed_crossfade` を通らず、走っている crossfade を終えない(R2 の見直し)、R1 の見直しの「回した窓の揺れの尾の向き」(fx の springs は回す前の枠で動くので、45° の窓を右へドラッグすると斜めに尾を引く。Wayfire は画面の座標で揺らすと思われるが確かめていない。ユーザーか計画の判断の候補)、R5 の本当の systemd の scope の止めは stand-in でしか試していない(ユーザーの最初の承認した回が初めての本物の試し)。
- **flaky**: `app::effects::mesh_gpu_tests::a_window_of_two_surfaces_wobbles_as_its_layer_on_the_gpu` が、作業木で GPU を並んで使う間に縁の 1–2 画素で時々落ちた(GATE と MIN の報告。統合の門では通った。bdf5e81 の上で確かめた者はいない)。`private_services::fixture_private_pipewire_links_two_nodes_without_a_session_manager` が統合の全部の段で 1 回落ちた(J-1327)。

## 7. 後に回したものの直し(2026-10-15、M4 の polish の作業者 POL)

- 6 章の minor 14 件と、開いた項(J-1222、J-1228、手のドラッグと `unsnap` の crossfade、J-1261、J-1255、J-1293)を、0a233a2 の上の作業木 `target/wt-m4-polish-POL` で試験を先に直した(赤は `target/m4/polish/red/<項目>/`、ログは `target/m4/polish/POL-logs/`、patch は `target/m4/polish/POL.patch`)。判断は judgment-log 27.3(J-1405–J-1427)、ADR-027 の追記「M4 の polish(POL)」、ADR-022 の S12 と S13 の追記。
- **R1-2**: lead だけ [0, 1] に clamp(CPU と `mesh.vert`。J-1405)。**R1-3**: `Wobbly::moves_after`(J-1406)。**R1-4**: 赤い親と白い子の層の GPU の試験、子の commit で revision と damage と画素が変わり、変えないフレームは描かない(合成した層の参照は記録の renderer で作れないので、surface ごとに色を変えた参照。J-1413)。**R2-4**: ghost は crossfade と滑りの描く所から(J-1407)。**R2-5**: 走っている crossfade の絵と混ぜ具合を次が引き継ぐ(新しい描画の道は作らない。J-1408)。**R2-6**: 写しはそれを記録した submit のもの(J-1409。J-1114 を改めた)。**R3-2**: `End::OutputChanged`(expo、switcher、cube。J-1410)。**R3-3**: `End::GroupsChanged`(expo と cube、開く途中か active のとき。J-1411)。**R3-4**: 縮図の使い回しの GPU の試験(変わらないフレームで Layer と MipGen がなく、群のない窓の縮図は 1 つ、中身を変えると 1 回だけ写して新しい色)。**R4-3**: `elements::plane::commit_of`(J-1414)。**R4-4**: 後処理の中心を出力の座標で(J-1415)。**R5-3**: 判断できるものがない soak を失敗に(J-1416。CP-M4-R1 の S4 も同じ直しをしたので、統合で S4 の形(`soak_length`、`GATE_SOAK_HOURS`)を採り、POL の L0 も残した。J-1433)。**R5-5**: `reserved` の検査(J-1417)。**R5-6**: L2 と e2e で差し替えの途中も見る(J-1418)。強めた e2e が、段 1 のホストを迎える束の中で隠れた窓が一度出力に入って出る欠陥を見つけ、束の順を直した(J-1426)。
- **開いた項**: J-1222 は出力の窓の選びを置きの下の外接に(滑りは入れない。J-1419)、J-1228 は置き場のない状態の変化で種を取らない(J-1420)、手のドラッグと `unsnap` は移動とリサイズの始まりで crossfade を終える(J-1421)、J-1261 は switcher の巡りも絞る(J-1422。前の窓が去ったときの列の跳びは見直しで直した: J-1427)、J-1255 はドラッグで出力が変わったら滑りを離れる(J-1423)、J-1293 は接続と Reset の数の INFO の行(J-1424)。
- **残したもの**: 回した窓の揺れの尾の向き(R1 の見直し)はユーザーの判断の候補のまま(J-1425、judgment-log の付録 A)。R1 の squeeze の行き先が矩形で回すときは外接(仕分けのまま)。R5 の本当の systemd の scope の止めは stand-in でしか試していない(ユーザーの最初の承認した回が初めての本物の試し)。
