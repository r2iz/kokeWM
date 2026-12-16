# 契約 v2 の段 3: 凍結の表、`Request::Toplevel` の状態の表、wire の見本の一覧(案)

m6-plan(第 1 版)の 3 の 44–46、4.3、5 章の K1–K5、12 の 6、17、21、26 を、段 3 の凍結の候補(K5)の前に決めておく表に落とした案。M4 の `docs/design/m4-stage2-freeze.md`(段 2 の凍結の表)と同じ形で、凍結の候補で ADR-022 の追記に移す(K5)。

- 作成: 2026-10-22(M6 の波 0 の作業者 W0C。m6-plan 5 章の波 0 の作業者 3 の分のうち 3 つ。4 つ目の 4.13 の結果の型は `docs/design/m6-output-change.md`)。ブランチ `m3`、5c089bc の上の作業木 `target/wt-m6-wave0-W0C`。文書だけで、生成も試験もしていない。判断は `judgment-log.md` の 60 章(作業者 W0C の節。J-3365–J-3396)。
- 状態: 案。A3(M6 の始め)で M5b の後の木と照らして確定し、CP-M6-0 の見直しに出す。注(2026-10-23、A3): **確定**(CP-M6-0 の見直しに出す版)。08c7527 の `PROTO`、`KP/`、`KC/app/policy*`、`CS/Koke.Policy.Host/` は 5c089bc と同じで、0 章の 4 つの食い違いと 1 章の照らしはそのまま効く。2026-10-23 の注の (1)–(5) を入れ、1.4 と 1.5 を全部の UI のメッセージと列挙の表にした(作業者 2 の表との合わせを閉じた。7 章の 1)。凍結するのは作ったものだけ(計画 12 の 21): デコレーションカーソル(おまけ)を削れば `declare_cursor = 19` と `DeclarationKind` の 4 を予約、ポリシーの overlay は作らないので `UiDeclare` の 3 を予約、段 4 の物(`ShaderFill`、効果、シェーダ)は入れない。判断は judgment-log 64 章。番号は K1 の最初に `protoc` 36.1 の記述子で 1 つずつ確かめ、変えたらここを直す(m4-stage2-freeze の番号の確かめと同じ)。
- 分担: UI の木のスタイル(`UiStyle`、`UiTransition`)、差分の操作(`UiPatch`、`UiOp`)、場所(`UiSlot`、`UiSlotId`)、`UiInsets` と上限と総予算の番号と意味は、同じ波の作業者 2 の表(m6-plan 4.3 のスタイルの表、4.3a、4.11 の案)に従う。この文書はそれらの型の名前と、契約の入口(oneof の枝、段 2 のメッセージへの足し、列挙の値)の番号を持つ。食い違えば A3 で 1 つにする。注(2026-10-23、A3): 1 つにした。`UiTransition` とスケッチの `UiSlot` は作らず(`UiNode.transition = 10` は予約、場所は `UiSlotId` と `UiDeclare.kind`)、全部の UI のメッセージと列挙の番号はこの文書の 1.4 と 1.5 が持つ。
- 5c089bc で照らしたこと(1 章の各行の「照らし」): `proto/kokewm/policy/v1/policy.proto`(862 行)、`crates/koke-policy/src/{session.rs, tier.rs, check.rs, contract.rs}`、`crates/koke-policy/tests/{compatibility.rs, tier2_fixtures.rs}`、`crates/kokewm-core/src/app/{activation.rs, policy.rs, policy/remote.rs}`、`policy/Koke.Policy.Host/{PolicySession.cs, PolicyHost.cs}`、`scripts/{e2e-tiers.sh, check-gpu.sh, tier1-subject.sh}`、`proto/kokewm/policy/v1/frozen/README.md`、ADR-022 の追記「M4 の段 2(凍結の候補)」の S1–S13。
- 略: `PROTO` = `proto/kokewm/policy/v1/policy.proto`、`KP/` = `crates/koke-policy/src/`、`KC/` = `crates/kokewm-core/src/`、`CS/` = `policy/`、`計画` = `docs/design/m6-plan.md`、`スケッチ` = `docs/design/policy-v2-proto-sketch.md`、`S2` などは ADR-022 の追記「M4 の段 2」の節。
- 注(2026-10-23、ユーザーとの C# の UI の木の相談。計画の頭の 2026-10-23 の追記、3 の 58–66、4.3 の 2026-10-23 の proto、ADR-031 決定 30–46、judgment-log 61 章): この表は A3 で次のように改める。(1) ポリシーの overlay の場所は段 3 に入れない(場所の種類の番号は段 4 へ予約)。`UiEvent.window` はいつも窓を名指す(1.4 の行の「なければ overlay」を外す)。見本 13 の overlay の CLICK は外す。(2) 足す入口: `Event.ui_state = 101`(`UiStateNotice`)、`UiPatch.window`、`UiOp` の `UpdateNode`、`UiDecoration` の `space`、`insets_cases`、`default_package`、`rebuild_on`。足す型と列挙(状態の空間、原子、照合、印、場合分け、アニメーション、結び、Aero の塗り)は 4.3 の 2026-10-23 の proto(番号は案)。(3) 2 章の送り分け: `Event.ui_state` は段 2 の接続に送らない。(4) wire の見本を足す: 先の評価した木(原子 2 つ、組 4)、組み直しの往復(`ui_state` と窓の差分)、insets の場合分け、Aero の塗り、既定のパッケージの木(`default_package`)。見本 3 の `ui-declare-builtin` は既定のパッケージの木の見本に読み替える(4.5 の形のまま)。(5) 段の互換の行列 (iii) の「組み込みに戻り」は写しの既定の段に戻る。
- 注(2026-10-23、CP-M6-0。judgment-log 65 章の J-3543、J-3544、J-3560。記録 `docs/design/cp-m6-0-review.md`): CP-M6-0 の見直し(2 回目の Codex の見直しの P2-06、P2-07)で、組み直しと再宣言の識別を段 3 に足した: `UiDeclare.revision = 4`、`UiPatch.revision = 4` と `rebuild_id = 5`(optional)、`UiStateNotice.revision = 4` と `rebuild_id = 5`、`UiEvent.revision = 6`、`DeclarationRefusal` の 4 `STALE`(1.4、1.5)。見本 20–22 を足した(4 章)。意味は計画 4.3a の「組み直し」「再宣言」。この版で凍結の候補の表を確定する(番号はこの後 K1 の最初に `protoc` の記述子で確かめる)。
- 注(2026-10-23、M6 の波 1a の作業者 K1。judgment-log 66.1 の J-3568–J-3592): K1 の最初に `protoc` 36.1 の記述子(`--include_imports --descriptor_set_out`)で、1.1、1.2、1.3、1.4、1.5 の番号、名前、oneof の所属、`optional`、`reserved` を 1 つずつ照らした(全部合った。照らしの道具は git の外の `target/m6/wave1a/K1-logs/tools/numbers.py`)。表から変えた所: (1) `RefusedDeclaration.reason` を `optional DeclarationRefusal` にした(ないこと = 段 2 の形に意味があるので `PROTO` の頭の規則のとおり。素の列挙では段 2 の 0 を厳しい読み手が `BadEnum` で捨てる。J-3569)。(2) デコレーションカーソル(おまけ)は CP-M6-3 の判定の前なので `Command.declare_cursor = 19` と `DeclarationKind` の 4 は足さず、予約もせず、注だけを置いた(計画 12 の 21。作れば C2 が足し、削れば K5 が `reserved`。J-3568)。(3) 4 章の見本は 1 つの向きに 1 つのファイルにした: 11 は `unknown-enum-to-policy-tier3` と `unknown-enum-from-policy-tier3`(表のまま)、16 は `ui-rebuild-to-policy` と `ui-rebuild-from-policy`、14 は作らない(おまけ)。足したキーは `"version"` と `"world"`(from_policy の窓の差分が照らす世界の窓。J-3585)。期待の形は `crates/koke-policy/tests/tier3_fixtures.rs` の頭。`.frames` は protobuf の `json_format` で JSON から作り(段 2 の見本の `.frames` を 1 バイトも違えず作り直せることを確かめた)、C# の `Tier3FixtureTests`(K3)が `KOKE_REGEN=1` で同じバイトを作る(注(2026-10-23、K3): 作った。Google.Protobuf の `JsonParser` で読んで書いた枠は 19 の `.frames` とバイトで同じで、`ui-non-finite` は NaN の符号だけが違ったので C# の書いたものにした。J-3750)。作り方の見本(6、7、9)の本体の SHA-256 は protobuf の encoder で求め、Rust の作り方と照らす(J-3586)。
- 注(2026-10-23、M6 の波 1b の作業者 U12。judgment-log 67.1 の J-3648、68.2 の J-3716): 2026-10-23 のユーザーの答えで、UI の木のノードの上限(4096。`koke_ui::limits::MAX_NODES`)を handshake でホストに知らせる(後で上げてもホストを壊さないため)。0 章の下の「`Welcome` は変えない(handshake は凍結。決定 3)」とぶつかるので、知らせ方(`Welcome` の段 3 のフィールドか、段 3 の最初の事象か)は K2 か K5 が決めて 1 章の表に足す(この作業では `PROTO` に触れていない)。統合の注(CP-M6-1。judgment-log 67 章の J-3668): K2 が決める。
- 注(2026-10-24、M6 の波 2a の作業者 K2。judgment-log 70.2、J-3824–J-3849): **知らせ方を `Welcome` の段 3 のフィールドに決めた**(`Welcome.ui_limits = 2`、新しいメッセージ `UiLimits { max_nodes = 1 }`。1.1 と 1.6 の行、2 章の行)。ADR-022 決定 3 は handshake の「形」(順、区切りと 1 MiB、`Hello` と `Welcome` の番号と選び方)を凍結し、「handshake でほかのことを伝えたくなったら、`Hello` と `Welcome` に新しいフィールドを足す(段に属する)」と足し方を書いている。1.1 の下の「`Welcome` は変えない(handshake は凍結)」はこの段 3 の範囲の選びで、決定 3 の禁止ではないので、その行を改めた。段 3 の最初の事象にしなかったのは、ホストが最初の宣言(Welcome と丸ごとの World の直後の `ResetDeclarations` と UI の宣言)の前に上限を持てる所が handshake だけだからで、事象にすると最初の宣言と順が競う。kokeWM の範囲は K2 で [1, 3](`PROTOCOL_VERSIONS`。段 1 を外して [2, 3] にするのは K5)。段 3 の接続にはいつも送り、段 2 以下には送らない(`tier::outgoing` も外す)。値は koke-policy が検べる上限(`KP/ui/limits.rs` の `MAX_NODES`。`koke_policy::ui::limits::announced`)で、`koke-ui` の `limits::MAX_NODES` と同じであることは app の L2 が見る。凍結の後に上げてもホストを壊さず、段 3 の間は 4096 より下げない(ユーザーの答え J-3648)。見本は足していない(`.frames` は C# の試験が作る。K4 が Welcome の見本と SDK の読みを足す)。
- 注(2026-10-24、M6 の波 2b の作業者 K4R。judgment-log 72.5 の J-4029–J-4031): **ホストの読みと見本 23 を足した**。C# のホストは `Welcome.ui_limits.max_nodes` を `WireMapping.NodeLimitOf` で読み、接続の `UiSession`(SDK の先の評価と上限の検べ)をその数で縛る。知らせがなければ段 3 の下限 4096(段 2 以下の接続は UI がない)、知らせがあればその数のまま(4096 より下に寄せない。凍結の表は kokeWM に下げないと約束させる)。見本 23 `welcome-ui-limits`(4 章)は段 3 の 4096、後の kokeWM が上げた 65,536、段 2 の知らせなしの 3 つの Welcome。見本 1 の Welcome(3)は `ui_limits` なしのまま(その見本は toplevel の求めを見るもので、ホストは既定の 4096 で読む)。

- 注(2026-10-29、M6 の波 4a の作業者 K5。judgment-log 81.4 の J-4609–J-4626): **凍結の候補にした**。`proto/kokewm/policy/v1/frozen/tier3.binpb` を作り(5 章)、1–3 章と 6 章の表を ADR-022 の追記「M6 の段 3(凍結の候補)」の T1–T6 に写した(正はそちら。この文書の表は指し示しとして残り、コードの注の「m6-stage3-freeze 2」などはここからそちらへ来る。M4 の J-1054 と同じ形)。おまけを作る判定(J-4532)のとおり、デコレーションカーソルを段 3 に入れた(`Command.declare_cursor = 19`、`DeclarationKind` の 4 `CURSOR`、`CursorId`、`CursorLook`、`UiNodeRef`、`CursorScope`、`CursorForm`、`DeclareCursor`。1.1、1.4、1.5 の行の注)。`CursorLook.tree` はスケッチの `UiTree`(作らなかった)の代わりに `UiNode`(根のノード)。kokeWM の範囲は [2, 3]、ホストも [2, 3](k = 2。6 章)。1 MiB を越える宣言の組を分ける形(K4R の J-4034 の案 `Commands.continues`)は段 3 に入れない(J-4614)。
- 注(2026-11-07、K5 の最後の凍結。judgment-log 92.8): **最後の凍結にした**。候補の後に段 3 の面は変わらず、作り直した `tier3.binpb` は候補とバイトまで同じ(5 章の注)。正は ADR-022 の追記「M6 の段 3(凍結の候補)」(T7 の注)のまま。

## 0. 概要

段 3(決定 12–14 と、決定 17 の段 3 の分)を M6 で作り、M6 のマージで凍結する。段 3 の面は**作ったものだけ**(計画 12 の 21): デコレーションカーソル(おまけ)を削ったら `Command.declare_cursor = 19` と `DeclarationKind` の 4 は `reserved` にして段 4 へ回す。凍結の候補の後に段 3 の面に足すものが見つかったら、足す前にユーザーに聞く(計画 2.3)。

5c089bc で分かった、計画の第 1 版と違う所(この案で直した。2 章の各行と 6 章):

1. **段 1 はまだ外れていない**: `KP/session.rs` の `PROTOCOL_VERSIONS` は [1, 2](試験 `session.rs:502` が見る)、C# のホストは `PolicySession.ProtocolVersion = 2, MinProtocolVersion = 1`、`KOKE_POLICY_HIGHEST_VERSION` は 1 か 2。ADR-022 には k = 2 の追記がない(決定 4 の表は「M6 [k, 3]」のまま、S1 は J-273 を名指すだけ)。計画 1.2 の 3 のとおり、K5 で書く。段 1 に依る今の試験の行き先は 6.3。
2. **段の外の要求は黙って期限まで待つ**: `KC/app/policy/remote.rs` の `send_with` は、`tier::outgoing` が `None` を返した要求を送らずに戻り、その要求は 100 ms の期限で FloatingPolicy の答えになる。計画 3 の 10 の「段 2 の接続には送らず FloatingPolicy が**その場で**許す」は、要求を作る前に段を見なければ満たせない(3 章の表の 0f)。
3. **`FromPolicy.declare_image` は命令でない**: `check::version` は `Command` の段を見る。`declare_image` は `FromPolicy` の枝なので、`Resync` と同じく `remote.rs` の FromPolicy の読みで段を見る(`version < Some(3)` なら捨てて WARN を 1 回)。
4. **`RefusedDeclaration` に理由の列挙がない**: 今の形は `{ kind, index, detail }`(`detail` は人のための文)。計画 4.11 と 3 の 52 の `DeclarationsRefused { reason: Budget(…) }` と `UnknownImage(key)` は、SDK が機械で読む(画像の送り直し)ので、段 3 で `reason` と `image` を足す(1 章)。

## 1. 凍結の表(段 3 で足すもの)

「なければ」は、そのフィールドを送らないときの意味。凍結するのは番号、名前、型、oneof の所属、列挙の値と、この表の意味。「段」は計画 12 の 2 の段(A は削らない、おまけは CP-M6-3 で判定)。

### 1.1 契約の入口

| 場所 | 番号 | 型 | 意味(なければ) | 段 | 決定、出どころ | 照らし(5c089bc) |
|---|---|---|---|---|---|---|
| `Request.toplevel` | 6 | `ToplevelRequest` | — | A | 決定 13、計画 3 の 10 | 空き。`PROTO:409` に注 `// 6: toplevel (version 3).` |
| `Reply.allow` | 3 | 既存の bool | `Request::Toplevel` の答えにも使う(新しい枝を足さない) | A | 決定 13「`Activate` と同じ形」 | 既存 |
| `FromPolicy.declare_image` | 6 | `DeclareImage` | — | A(U0) | 決定 14、計画 3 の 52 | 空き。注 `// 6: declare_image (version 3).` |
| `Event.images_evicted` | 13 | `ImagesEvicted` | — | A(U0) | 計画 3 の 52、4.10 | `Event.kind` の次の空き(1–12 を使用) |
| `Welcome.ui_limits` | 2 | `UiLimits` | 段 2 以下の接続(UI がない)。段 3 の接続ではいつもある | A | ユーザーの答え J-3648、CP-M6-1 の J-3668、ADR-022 決定 3 の「`Hello` と `Welcome` に新しいフィールドを足す」(K2、2026-10-24) | `Welcome` は 1 だけ |
| `Event.ui` | 100 | `UiEvent` | — | A | 決定 12 | `reserved 100 to 199` を `102 to 199` に縮める(A3: `ui_state` と一緒に) |
| `Event.ui_state` | 101 | `UiStateNotice` | — | A | 計画 3 の 59(2026-10-23。A3 で足した) | 同上 |
| `Command.ui_declare` | 100 | `UiDeclare` | — | A | 決定 12 | `reserved 100 to 199` を `102 to 199` に縮める |
| `Command.ui_patch` | 101 | `UiPatch` | — | A | 決定 12 | 同上 |
| `Command.declare_cursor` | 19 | `DeclareCursor` | — | おまけ。削ったら `reserved 19;` | 決定 14、計画 12 の 21 | 空き(`Command.kind` は 1–18) |
| 注(K5) | | | | 作る(J-4532)。入れた: 段 3 | | `PROTO` の 19 に `DeclareCursor declare_cursor` |
| `RefusedDeclaration.reason` | 4 | `DeclarationRefusal` | 段 2(理由は `detail` の文だけ) | A | 計画 4.11、3 の 52 | `RefusedDeclaration` は 1–3 |
| `RefusedDeclaration.image` | 5 | bytes(32) | 理由が `UNKNOWN_IMAGE` でない | A | 計画 3 の 52 | 新 |
| `RefusedDeclaration.slot` | 6 | `UiSlotId` | UI の宣言でない | A | 新(SDK がどの場所の宣言を直すかを知る) | 新。型は 1.4 の `UiSlotId`(A3) |

- `index` の意味の足し: UI の宣言(`ui_declare`、`ui_patch`)では、その命令の `Commands` の中の位置。`DeclareImage`(FromPolicy の枝で、列がない)では 0。
- 段 3 で足さないもの: `ToPolicy` と `Hello` は変えない(handshake は凍結。決定 3)。`Answer`、`Reply` に新しい枝はない。注(2026-10-24、K2): `Welcome` には段 3 のフィールド `ui_limits = 2` を足した(上の行。決定 3 の足し方。handshake の順、区切り、番号、選び方は変えない)。`UiLimits` の意味: `max_nodes` は 1 つの場所の木(窓の差分の後の木も)のノードの上限で、越える宣言は `INVALID`。段 3 では 4096 以上。後の kokeWM は上げてよく、下げない。ホストは上限を読んで自分の木を縛る(K4)。

### 1.2 新しいメッセージ(toplevel)

```proto
// Where a taskbar wants a window fullscreen. Version 3.
message FullscreenAction {
  bool fullscreen = 1;
  // Absent: the output the window is on. Not sent when `fullscreen` is false.
  PolicyOutputId output = 2;
}

// What a taskbar (wlr-foreign-toplevel-management) asks of a window. Version 3.
message ToplevelAction {
  oneof kind {
    Empty activate = 1;
    Empty close = 2;
    bool set_minimized = 3;
    bool set_maximized = 4;
    FullscreenAction set_fullscreen = 5;
  }
  // 6: set_rectangle, a hint kokeWM keeps itself (m6-plan 12.6): never a request.
  reserved 6;
}

// Answered as Activate is: `Reply.allow`, after the commands decided along with it.
// 100 ms; FloatingPolicy allows. Version 3.
message ToplevelRequest {
  PolicyWindowId id = 1;
  ToplevelAction action = 2;
}
```

- スケッチ 5.1 からの改め: `set_rectangle = 6` を外して `reserved`(計画 12 の 6、J-393)。`unset_*` は bool の偽、`unset_fullscreen` は `fullscreen = false`。
- `PolicyWindowId` は `wm::export` の `ExportId` → `WindowId` → `PolicyWindowId` の写しで app が作る(決定 13 の 2 つ目。内部の型を契約に出さない)。

### 1.3 新しいメッセージ(画像)

```proto
// An image the policy's declarations name by its key, sent once per connection before its
// first use (one image a message). kokeWM checks the key and keeps the image across
// generations and the host's restarts. Version 3.
message DeclareImage {
  // SHA-256 of "kokewm-image-v1", width, height and scale120 (each a little-endian u32),
  // then rgba.
  bytes key = 1;
  uint32 width = 2;
  uint32 height = 3;
  // The output scale the pixels are for, in 120ths (120 to 480).
  uint32 scale120 = 4;
  // Premultiplied RGBA8, rows top to bottom, SDR colors (1.0 is the reference white).
  bytes rgba = 5;
}

// kokeWM no longer holds these images: the host sends them again before it uses them.
// Version 3.
message ImagesEvicted {
  repeated bytes keys = 1;
}
```

- スケッチ 5.2 からの改め(計画 3 の 52 の鍵に合わせた。J-3366): `sha256`(rgba だけの hash)を `key`(寸法とスケールを含む hash)に、`double scale` を `uint32 scale120` にした。鍵を決まったバイトで作るため(double のバイトを hash に入れない)と、DP-2 の 1.5 の画像(180)を正確に名指すため。範囲は計画 4.10 の「scale 1–4」を 120–480 に写したもの。kokeWM は鍵を app で検算する(`sha2`。koke-policy の依存は増やさない。決定 14)。

### 1.4 新しいメッセージ(UI の木)

注(2026-10-23、A3): 波 0 の「計画 4.3 の形のまま。下の 4 つのほかは作業者 2 の表」を、全部の UI のメッセージの番号の表にした。本文の proto は計画 4.3(段 3 の最後の形)で、この表と同じ番号。食い違えばこの表が勝ち、計画を同じコミットで直す。`reserved` は前の案で使った番号で、凍結の記録に入れて使い回さない。

| メッセージ | フィールド(番号) | 注 |
|---|---|---|
| `UiNodeId` | `value` 1(uint32) | SDK の構造の ID。0 はノードを名指さない |
| `UiSlotId` | `value` 1(uint32) | ホストが付ける。スケッチの `UiSlot`(oneof の場所)は作らない(場所の種類は `UiDeclare.kind`) |
| `UiDeclare` | `slot` 1、oneof `kind` { `decoration` 2 }、`reserved 3`(ポリシーの overlay。段 4)、`revision` 4(uint32。CP-M6-0) | kind なしは場所を忘れる。スケッチの `UiTree` は作らない(`UiDecoration.root`)。`revision` はホストが付ける 0 でない値で、場所の宣言ごとに新しい値(0 は `INVALID`)。kokeWM は等しいかだけを見る |
| `UiDecoration` | `match` 1(段 2 の `WindowMatch`)、`insets` 2、`root` 3、`space` 4、`insets_cases` 5、`default_package` 6、`rebuild_on` 7 | `match` は段 2 の型を使い回す(J-3367 を確定。題と app_id の照合は原子の `UiMatcher`) |
| `UiInsets` | `top` 1、`right` 2、`bottom` 3、`left` 4(uint32) | |
| `UiNode` | `id` 1、`role` 2(optional)、`edges` 3(既存の `ResizeEdges`)、`children` 4、`content` 5、`style` 6、`hover` 7、`pressed` 8、`reserved 9, 10`(`inactive`、`transition`。名も予約)、`edge_band` 11(optional)、`motion` 12、`cases` 13、`present` 14、`animation` 15、`animations` 16、`bindings` 17 | `role` は「0 は送らない」の規則で、ない = 役割なしにするため optional |
| `UiContent`(oneof `kind`) | `box` 1、`text` 2、`image_key` 3、`client_area` 4、`icon` 5 | `image_key` は 1.3 の `key`。段 4 の `ShaderFill` の置き場(この oneof か `UiFill` の oneof)は M7 が決める(ADR-032 決定 9 の注)。どちらも oneof の足し算で段 3 を変えない |
| `UiText`(oneof `kind`) | `literal` 1、`window_title` 2、`window_app_id` 3 | |
| `UiStyle` | レイアウト 1–14、`reserved 20, 24`(`background`、`shadow`。名も予約)、`border_width` 21、`border_color` 22、`corner_radius` 23、`opacity` 25、文字 30–35、`offset` 40、`scale` 41、`rotation` 42、`origin` 43、`fill` 44、`backdrop` 45、`shadows` 46、`blend` 47 | 列挙のフィールドは全部 optional |
| `UiEdges`、`UiVec2`、`UiOrigin` | `top` 1 … `left` 4 / `x` 1、`y` 2 | |
| `UiLength`(oneof `kind`) | `auto` 1、`px` 2、`fraction` 3 | |
| `UiFontFamily`(oneof `kind`) | `generic` 1、`name` 2 | |
| `UiFill`(oneof `kind`) | `solid` 1、`gradient` 2、`image` 3 | |
| `UiGradient` | oneof `shape` { `linear_degrees` 1、`radial` 2 }、`stops` 3 | |
| `UiRadial`、`UiStop` | `center` 1、`radius` 2 / `offset` 1、`color` 2 | |
| `UiImageFill` | `image_key` 1、`anchor` 2(optional)、`fit` 3(optional)、`opacity` 4(optional) | |
| `UiBackdrop` | `blur_radius` 1、`saturation` 2(optional)、`tint` 3、`under_client` 4(optional) | |
| `UiShadows`、`UiShadow` | `items` 1 / `color` 1、`radius` 2、`offset_x` 3、`offset_y` 4、`spread` 5、`blend` 6(optional) | 包みは「未指定」と「影なし」を分ける |
| `UiPatch` | `slot` 1、`ops` 2、`window` 3、`revision` 4(uint32)、`rebuild_id` 5(optional uint32。CP-M6-0) | `window` のある差分はその窓の前の差分を丸ごと置き換える。`revision` が場所の今の宣言と違えば、場所の差分は `STALE`、窓の差分は捨てる(DEBUG と数)。`rebuild_id` は窓の差分が答える知らせ(計画 4.3a の「組み直し」) |
| `UiOp`(oneof `kind`) | `replace` 1、`insert` 2、`remove` 3、`set_style` 4、`set_text` 5、`set_insets` 6、`set_motion` 7、`update_node` 8 | |
| `UiInsert`、`UiSetStyle`、`UiSetText`、`UiSetInsets`、`UiSetMotion` | `parent` 1、`index` 2、`node` 3 / `id` 1、`state` 2、`style` 3 / `id` 1、`text` 2 / `insets` 1、`cases` 2 / `id` 1、`motion` 2 | |
| `UiEvent` | `slot` 1、`window` 2(いつもある)、`node` 3、`kind` 4、`button` 5、`revision` 6(CP-M6-0) | スケッチ 5.3 に `button` を足した(1.5)。`revision` は押したときの場所の宣言で、ホストは今の revision でない事象を今の callback に渡さない |
| `UiMotion` | `tracks` 1、`reserved 2`(`origin`。`UiStyle.origin` へ) | |
| `UiTrack`、`UiSegment` | `trigger` 1、`segments` 2、`repeat` 3(optional) / `delay_ms` 1、`duration_ms` 2、`value` 3、`curve` 4(段 2 の `Curve`) | |
| `UiMotionValue`(oneof `kind`) | `offset` 1、`scale` 2、`rotation` 3、`opacity` 4、`tint` 5 | |
| `UiStateSpace`、`UiAtom`(oneof `kind`) | `atoms` 1 / `state` 1、`matcher` 2 | |
| `UiMatcher` | `field` 1、`kind` 2、`pattern` 3 | |
| `UiMask`、`UiCase`、`UiInsetsCase` | `bits` 1 / `when` 1、`style` 2 / `when` 1、`insets` 2 | |
| `UiRebuildInputs`、`UiStateNotice` | `atoms` 1、`title` 2、`app_id` 3 / `slot` 1、`window` 2、`atoms` 3、`revision` 4、`rebuild_id` 5(CP-M6-0) | `rebuild_id` は kokeWM が窓と場所ごとに増やす uint32(wrap してよい。等しいかだけを見る) |
| `UiAnimation`(oneof `kind`) | `none` 1、`spring` 2、`timed` 3(段 2 の `AnimationSpec`) | |
| `UiSpring`、`UiPropertyAnimation` | `response` 1、`damping_fraction` 2 / `property` 1、`animation` 2 | |
| `UiBinding` | `target` 1、`source` 2、`component` 3、`stages` 4、`mix_to` 5 | |
| `UiStage`(oneof `kind`)、`UiMap`、`UiClamp`、`UiRubber` | `map` 1、`clamp` 2、`rubber` 3 / `in0` 1 … `out1` 4 / `min` 1、`max` 2 / `min` 1、`max` 2、`range` 3 | |
| `UiLimits` | `max_nodes` 1(uint32) | `Welcome.ui_limits`(1.1。K2、2026-10-24) |
| `CursorId`、`CursorLook`、`CursorScope`、`UiNodeRef`、`DeclareCursor` | スケッチ 5.2 のまま(`CursorLook.image` は 1.3 の `key`、`UiNodeRef.slot` は `UiSlotId`) | おまけ。削ったら足さない |
| 注(K5) | `CursorId { value 1 }`、`CursorLook` oneof `kind` { `image` 1(bytes)、`tree` 2(`UiNode`) }、`UiNodeRef { slot 1、node 2 }`、`CursorScope` oneof `kind` { `everywhere` 1、`windows` 2(`WindowMatch`)、`hover` 3(`UiNodeRef`) }、`DeclareCursor { id 1、look 2、hotspot 3、scope 4、form 5、brightness 6 }` | 作った。`look` がなければ忘れる(ほかのフィールドは読まない)。`look` があれば `hotspot`、`scope`、`form`(0 でない)が要る。`brightness` の 0 は 1.0。kokeWM の検べは `KP/cursor.rs`(束の後の組で。64 の id、鍵 32 バイト、知らない画像は `UNKNOWN_IMAGE`、木はクライアントの場所と役割と縁とガラスなしの 64 ノードまで、NaN と無限は `INVALID`、明るさは 0–8、hotspot は ±256 にクランプ) |

### 1.5 列挙の値(凍結)

| 列挙 | 値 |
|---|---|
| `DeclarationKind`(足す) | 4 `CURSOR`(おまけ。削ったら `reserved 4;`)、5 `IMAGE`(`DeclareImage` の断り)、6 `UI`(`ui_declare`、`ui_patch` の断り)。スケッチの 4–6 の順のまま |
| `DeclarationRefusal`(新) | 0 UNSPECIFIED、1 `INVALID`(上限か 4.3a の意味の表に反した。`detail` が何か)、2 `BUDGET`(4.11 の総予算。`detail` がどの予算か)、3 `UNKNOWN_IMAGE`(知らない画像の鍵。`image` が鍵)、4 `STALE`(場所の差分の `revision` が場所の今の宣言と違う。`slot` が場所。SDK は宣言し直す。CP-M6-0) |
| `UiRole` | 0 UNSPECIFIED、1 `CLOSE`、2 `MAXIMIZE`、3 `MINIMIZE`、4 `MOVE`、5 `RESIZE_EDGE`、6 `TITLE`、7 `CUSTOM`(スケッチ 5.3 のまま) |
| `UiIcon` | 0 UNSPECIFIED、1 `CLOSE`、2 `MAXIMIZE`、3 `RESTORE`、4 `MINIMIZE`(計画 4.3。状態で選ぶ値は作らない。計画 4.3a の「icon の切り替え」) |
| `UiEventKind` | 0 UNSPECIFIED、1 `CLICK`(左、右、中のどれかのボタンをそのノードの上で押して放した。スケッチの `PRESSED` を改名。1.5 の注) |
| `UiStyleState` | 0 UNSPECIFIED、1 `BASE`、2 `HOVER`、3 `PRESSED`、`reserved 4`(`INACTIVE`) |
| `UiDirection`、`UiAlign`、`UiJustify`、`UiGenericFamily`、`UiTextAlign`、`UiOverflow` | 計画 4.3 の proto の値(どれも 0 は UNSPECIFIED) |
| `UiAnchor`、`UiFit`、`UiBlend` | `NODE` 1、`WINDOW` 2、`SCREEN` 3 / `STRETCH` 1、`TILE` 2、`COVER` 3 / `NORMAL` 1、`ADD` 2、`SCREEN` 3、`MULTIPLY` 4 |
| `UiTrigger` | 1 `APPEAR`、2 `HOVER_ENTER`、3 `HOVER_LEAVE`、4 `PRESS`、5 `RELEASE`、6 `FOCUS_GAIN`、7 `FOCUS_LOSS`、8 `CLICK` |
| `UiStateAtom` | 1 `HOVERED`、2 `PRESSED`、3 `FOCUSED`、4 `MAXIMIZED`、5 `FULLSCREEN`、6–9 `SNAPPED_{LEFT, RIGHT, TOP, BOTTOM}`、10 `MOVING`、11 `RESIZING`、12 `URGENT`、13 `XWAYLAND` |
| `UiMatchField`、`UiMatchKind` | `TITLE` 1、`APP_ID` 2 / `EXACT` 1、`PREFIX` 2、`GLOB` 3 |
| `UiProperty` | 1 `FILL`、2 `BORDER`、3 `COLOR`、4 `OPACITY`、5 `CORNER_RADIUS`、6 `SHADOWS`、7 `TRANSFORM`、8 `BACKDROP`、9 `LAYOUT` |
| `UiBindTarget` | 1 `OFFSET_X`、2 `OFFSET_Y`、3 `SCALE`、4 `SCALE_X`、5 `SCALE_Y`、6 `ROTATION`、7 `OPACITY`、8 `FILL_MIX`、9 `COLOR_MIX`、10 `SHADOW_MIX` |
| `UiInteraction`、`UiInputComponent` | `POINTER` 1、`PRESS` 2、`WINDOW_DRAG` 3、`WINDOW_RESIZE` 4 / `X` 1、`Y` 2、`LENGTH` 3、`VELOCITY_X` 4、`VELOCITY_Y` 5、`SPEED` 6 |
| `CursorForm` | 0 UNSPECIFIED、1 `REPLACE`、2 `DECORATE`(おまけ。スケッチ 5.2) |
| 注(K5) | `DeclarationKind` の 4 `CURSOR` と `CursorForm` の 3 つを入れた(作る判定。J-4532) |

- **`UiEventKind` と `UiEvent.button`**(J-3368): 今の組み込みのボタンは「左のボタンを押して放したとき」に働く(`KC/app/decoration.rs` の頭)。スケッチの `PRESSED` は押した瞬間に読めるので、役割のノードと同じ意味の `CLICK` に改め、どのボタンかは `button`(evdev の `BTN_LEFT` 0x110、`BTN_RIGHT` 0x111、`BTN_MIDDLE` 0x112。ほかのボタンは送らない)で渡す。凍結の後に列挙の値は足せない(段 4 まで待つ)ので、右クリックの menu の類が段 3 の中で書けるようにする。押しの始まりやドラッグの事象は足さない(Custom のノードの当たりはクリックだけ。計画 11 章の「ポリシーの overlay の入力の広げ」)。
- 知らない列挙の値は今までどおり厳しい変換で `BadEnum`(その FromPolicy を丸ごと捨てる)。

### 1.6 新しいメッセージの一覧(段 3)

`FullscreenAction`、`ToplevelAction`、`ToplevelRequest`、`DeclareImage`、`ImagesEvicted`、`UiLimits`(K2)、`DeclarationRefusal`(列挙)と、1.4 と 1.5 の UI のメッセージと列挙の全部(A3 で作業者 2 の表と 1 つにした)。おまけを作るなら `CursorId`、`CursorLook`、`CursorScope`、`UiNodeRef`、`DeclareCursor`、`CursorForm`。

## 2. 段ごとの送り分け(S5 に段 3 の列を足す)

kokeWM の範囲は [2, 3]、ホストは [2, 3](J-273 の k = 2)。段 1 の列は外す(計画 1.2 の 3)。

| もの | 段 2 | 段 3 |
|---|---|---|
| `Welcome.ui_limits` | 送らない(K2) | 送る |
| `Request.toplevel` | 作らない。FloatingPolicy が**その場で**許す(期限を待たない。0 章の 2) | 送る |
| `Event.ui`、`Event.ui_state`、`Event.images_evicted` | 送らない | 送る |
| `RefusedDeclaration.reason`、`image`、`slot`、`DeclarationKind` の 4–6 | 送らない(段 3 の宣言は段 2 の接続では断るので、断りの知らせも段 2 の形) | 送る |
| ホストの `FromPolicy.declare_image` | 送らない。kokeWM は FromPolicy の読みで段を見て捨てる(WARN を種類ごとに 1 回、切らない。0 章の 3) | 送る |
| ホストの `Command.ui_declare`、`ui_patch`、`declare_cursor` | 送らない。kokeWM は `check::version` で断る(種類ごとに 1 回 WARN、切らない) | 送る |
| 注(K5) | C# の `TierGate.VersionOf` の `DeclareCursor` は 3(SDK のカーソルの API は C5。注(2026-10-29、C5): 作った: `Command.DeclareCursor` と `PolicyBuilder.Cursors`)。kokeWM の `Command::version` も 3 | |
| Welcome での宣言の組 | UI の木を写しの既定の段(なければ非常の枠)に、カーソルを普通のカーソルに戻す(計画 3 の 45、3 の 63。A3)。窓ごとの組み直しの差分を捨てる。画像の置き場は消さない。前の段 3 の接続の `Event.ui` と `Event.ui_state` で送っていないものは捨てる | 組は前のまま(ADR-022 決定 15) |

- `tier::outgoing`(`KP/tier.rs`)は段 2 と 3 を同じ枝で送る(`version >= 2`)。段 3 の分は `version >= 3` の枝を足し、段 2 では `Request::Toplevel` と `Event::Ui`、`Event::ImagesEvicted` に `None`、`DeclarationsRefused` の段 3 のフィールドを外す。`None` の要求は app が作らない(上の 1 行目)ので、`outgoing` の `None` は守りの 2 重目。
- C# の `TierGate`(ADR-022 の追記 M4 の波 1 の 8)は、段 2 を選ばれた接続に段 3 の命令と `DeclareImage` を送らず、種類ごとに 1 回ログに書く(K3)。
  - 注(2026-10-23、K3。judgment-log 68.4): 作った(`TierGate.VersionOf` の `UiDeclare` と `UiPatch` は 3、`TierGate.Image`)。C# のホストは [1, 3] を話す(J-3742)。
  - 注(2026-10-23、CP-M6-2 の D3-1。judgment-log 69.3 の J-3788): 返事の命令(コールバックの `Reply.Run`、wire の `Reply.commands`)も、どの版でも同じ門を通る(前は段 1 でしか通らず、段 2 の接続に UI の命令が届いた)。

## 3. `Request::Toplevel` の状態の表(計画 4.3 の表を広げた。L0 の表の試験にする)

`Request::Toplevel { id, action }`。答えは `Reply.allow` と `Answer.along`。期限は `Activate` と同じ 100 ms(`KC/app/policy.rs` の `budget`)。表は上から見る。0 の行は kokeWM の門で、決定点に来る前に決まる。

| # | 状態 | きっかけ | 振る舞い | L0 の行の名(案) |
|---|---|---|---|---|
| 0a | — | handle が Inert(`closed` の後)か、その resource が消えた | wire の層で無視(4.4a)。決定点に来ない | `protocols::foreign_toplevel::tests::requests_on_a_closed_handle_are_ignored` |
| 0b | — | `ExportId` が今の窓に解けない(unmap の途中) | 何もしない | `a_request_for_a_window_that_went_does_nothing` |
| 0c | — | 求めが今の状態と同じ(最小化の窓に `set_minimized(true)`、最大化でない窓に `set_maximized(false)`、同じ出力で fullscreen の窓に `set_fullscreen`、fullscreen でない窓に `fullscreen = false`) | 聞かずに何もしない(状態の事象は変わらないので送らない)。ただし同じ窓の同じ種類の待っている求めは取り消す(行 6。来た答えは `AnswerDropped`)。`activate` と `close` はいつも求める(activate は最小化の戻し、群の切り替え、前に出すを含む) | `a_request_that_changes_nothing_is_not_asked` |
| 0d | — | FloatingPolicy の間(ホストがいない、GiveUp、手での退避) | FloatingPolicy がその場で許す(聞かない) | `floating_allows_at_once` |
| 0e | — | 段 2 の接続 | 作らず、FloatingPolicy がその場で許す(2 章) | `a_session_of_version_2_is_not_asked` |
| 0f | — | lock の間の `activate` | 聞かずに解除まで待つ(同じ窓の最新の 1 つだけ。xdg-activation の `until_unlocked` と同じ)。同じ窓の待っている `activate` の求めは取り消す(行 6。来た答えは `AnswerDropped`、`along` も捨てる)。解除のときに今の世界で求める。`close` と状態の変更は lock の間も求める(計画 4.3) | `an_activate_while_locked_waits_for_the_unlock` |
| 1 | 求めた | 期限の内に `allow = true` | `along` を先に当て(束。S7.5)、その後の世界で窓がまだあれば行う: `activate` は xdg-activation の許しと同じ手順(最小化を戻し、ポリシーの隠しを解き、前に出してフォーカス。群に隠れた窓は J-798 の例外でその出力を窓の群にする)、`close` は xdg の close、`set_minimized` は `SetMinimized`(遷移は遷移の規則の表の「最小化(クライアント)」の行。行き先は `set_rectangle` の手がかり。計画 W4)、`set_maximized` と `set_fullscreen` はクライアントの求めと同じ道(「大きさの状態(クライアント)」の行)。`along` が窓を消したら行わず `AnswerDropped` 注(2026-12-06、ユーザーの答え「KW1 で直す (Recommended)」。judgment-log 148.1 の J-12266、148.2 の J-12271、J-12276): 版 3 からのどの版でも、線を変えずに、許した `set_minimized(false)`(戻し。行 0c のとおり最小化した窓にだけ聞く)は、答えを当てる時に窓がまだ map されていれば `activate` と同じ手順で仕上げる(戻し、ポリシーの隠しを解き(前の素の戻しはしなかった)、窓のワークスペースを見せ、前に出してフォーカス。typing の規則なし)。その間に別の道で戻った窓も前に出してフォーカスする(ポリシーは最小化した窓で決めた)。map されていない窓(アプリがトレイに隠した窓)は前のまま `SetMinimized` だけ(`along` は当てるので、SDK の `ActivateGroup` が添えてあればワークスペースは切り替わる。戻しはその窓にフォーカスを渡さないが、切り替えはいつもどおりフォーカスを動かす: フォーカスの窓を隠せば、見せる窓のうち最後にフォーカスした窓へ移る。2026-12-07 の注、148.7 の J-12329。2026-12-12 に改めた、151 章の CP3 の段 N の FOCUS#8: 前は「どの窓にもフォーカスは行かない」と書いていた。行と KW1 は変えない。留める試験 `an_unmapped_windows_restore_leaves_the_focus_to_the_switch_along_it`)。この答えは m8-stage5-freeze 0 章の「段 2–4 の面と意味の読みは変えない」をこの行について覆す。留める試験(148.4): `app::policy::toplevel` の `an_allowed_restore_activates_while_its_window_is_mapped`、`app::policy::tests::tier3` の `an_allowed_restore_is_an_activation_after_its_commands`、`a_restore_answered_after_the_window_was_restored_still_activates_it`、`an_allowed_restore_answered_after_its_window_unmapped_restores_it_without_the_focus`。 | `allowed_after_its_commands`、`allowed_activate_of_a_hidden_group_switches_it`、`commands_that_close_the_window_drop_the_answer` |
| 2 | 求めた | 期限の内に `allow = false` | 行わない。`along` は当てる(`Activate` と `ActivateGroup` と同じ)。ポリシーは断って `along` に自分の遷移の `SetMinimized` を入れられる(`Reply.allow` は遷移を持たない) | `denied_applies_its_commands` |
| 3 | 求めた | 100 ms の時間切れ | FloatingPolicy が代わりに答える(許す)。後で来た答えは `AnswerDropped`(`along` も捨てる) | `late_answer_is_dropped` |
| 4 | 求めた | 種類の違う答え(`ManageReply`、`ActivateGroupReply` など) | 答えのないものとし、代わりの答え(許す)をその場で当てる(B9-02 のまま)。`along` は捨て `AnswerDropped` | `an_answer_of_another_kind_is_dropped` |
| 5 | 求めた | 答えの前に窓が消えた | 求めを捨て、来た答えは `AnswerDropped`(`along` も捨てる) | `the_window_went_before_the_answer` |
| 6 | 求めた | 同じ窓の同じ種類の次の求め(種類: activate、close、minimized、maximized、fullscreen) | 新しい求めが勝ち、古い答えは `AnswerDropped`。新しい求めが聞かれないとき(行 0c、0f)も古い求めは取り消す(時間切れでも FloatingPolicy の答えを当てない)。違う種類の求めは並んで待ち、答えの順に当てる 注(2026-12-06。judgment-log 148.2 の J-12272): 行 9 で解除を待つ許した戻しも、同じ窓の同じ種類の新しい求め(聞かれない行 0c の求めも)が取り消し、答えを `along` ごと捨てる(`AnswerDropped`)。解除を待つ枠は窓ごとに 1 つで、`activate` と戻しが分け合う(新しい `activate` か戻しが置き換える)。留める試験(148.4、148.7): `a_newer_request_cancels_a_waiting_one_of_its_kind`、`a_waiting_restore_and_activation_of_a_window_replace_each_other`、tier3 の `a_minimize_while_a_restore_waits_for_the_unlock_cancels_it`。 | `a_newer_request_of_the_same_kind_wins` |
| 7 | 求めた | 手での退避 | FloatingPolicy がその場で許す。退避の間の答えは捨て、`AnswerDropped` は送らない(決定 20) | `manual_failover_allows_at_once` |
| 8 | 求めた | ホストが切れた、GiveUp | 待っている求めは今の要求の規則のまま FloatingPolicy が答える(`Activate` と同じ。K2 で `app::policy` の切断の道と照らす) | `a_cut_host_leaves_floating_the_answer` |
| 9 | 許した | `activate` を当てる時に lock されていた | `along` と一緒に解除まで待つ(`Waiting::Allowed { along }`。S7.7)。待つ間に窓が消えたら `along` も捨て `AnswerDropped` 注(2026-12-06。judgment-log 148.2 の J-12272): 行 1 の注のとおり `activate` として仕上げる戻し(map された窓の許した `set_minimized(false)`)も、lock の間は同じく解除まで待つ(`Waiting::Allowed { action, along }`)。解除の時は待った動作で答えと同じに決め直す: map されている窓は `activate` として仕上げ(その間に戻った窓も)、その間に unmap された窓は戻すだけ。版 3 からのどの版でも。留める試験(148.4): tier3 の `an_allowed_restore_while_locked_waits_for_the_unlock_with_its_commands`、`a_restore_that_waited_for_the_unlock_of_a_window_that_unmapped_restores_it_without_the_focus`。 | `an_allowed_activate_waits_for_the_unlock_with_its_commands` |

- **typing の規則は当てない**(J-3369): xdg-activation の「打っている間は前に出さない」(`KC/app/activation.rs`、WF の focus-steal-prevent)は、クライアントが自分の窓を求めるときの守り。タスクバーの activate はユーザーがシェルを押した結果で、打っている窓から焦点を奪うのが求め。
- `set_fullscreen(output)` の `wl_output` は app が `OutputId` → `PolicyOutputId` に写す。知らない出力か消えた出力は `output` なし(窓の今の出力)。
- DefaultPolicy(K3)はどれも許し、`activate` の窓が今の群でなければ `along` に `ActivateGroup` を入れる(計画 3 の 11)。FloatingPolicy は許す(`KP/floating.rs` に `RequestKind::Toplevel` の枝)。 注(2026-12-06。judgment-log 148.2 の J-12275): SDK の DefaultPolicy(と `PolicyBuilder` の作ったポリシー)は、要求の世界が最小化と見せる窓の許した `set_minimized(false)` にも同じく `ActivateGroup` を入れる(kokeWM がそれを `activate` として仕上げるので。行 1 の注)。手で書いたポリシーと FloatingPolicy では、kokeWM の `activate` の手順が窓のワークスペースを見せる。
- 試験: L0 は `KC/app/policy/toplevel.rs`(仮。K2)の表、L2 は Fixture と試験のクライアントで 1–9 の行(許し、断り、時間切れ、窓の消え、GiveUp、段 2 の接続、lock)。
  - 注(2026-10-24、K2): 作った。`KC/app/policy/toplevel.rs` の `TaskbarAction`(app の側の型。契約の `ToplevelAction` への写しは bridge だけ)、`TaskbarRequests`(行 6 の置き換え、行 5 と 9 の忘れ、行 0f と 9 の解除待ち)と `State::{taskbar_request, ask_taskbar}`(`ExportId` → `WindowId` は `app::toplevel_list`、`WindowId` → `PolicyWindowId` は bridge)。行 0d、0e、3、4、7、8 は `Failover` の今の道(主が答えない間と段にない要求はその場で FloatingPolicy、時間切れ、種類違いの答えの差し替え)。行 1 の「`along` が窓を消したら」は、`along` にその窓の `Close` があれば行わず `AnswerDropped`(命令はその場で窓を消さないので、閉じる命令を消すことと見る)。L0 は `toplevel::tests` の 4 本(0c、5、6、0f と 9)、L2 は `app::policy::tests::tier3` の 6 本(1 と 2、0c と閉じる along、3 と 4、5 と 6、0e と 8、0f と 9)。行 7(手での退避)は `Failover` の主が答えない間と同じ道で、L2 の別の本を足していない。行 0a は W3 の wire の層。
  - 注(2026-10-24、CP-M6-2 の 2 回目の E2-1): 行 6 の取り消しを `ask_taskbar` の頭(行 0b の後、行 0c と 0f の前)の `TaskbarRequests::cancel_asked` にした。前は聞くとき(`asked`)だけが置き換え、変えない求め(行 0c)と lock の間の `activate`(行 0f)は古い求めを残し、その許しか時間切れの FloatingPolicy の許しが新しい求めと逆のことをしていた。取り消した求めの答えは「待っていない答え」の道で `AnswerDropped`(時間切れの代わりの答えは何もしない)。L0 は行 6 の 1 本を `cancel_asked` で書き直し、L2 は `tier3` に 3 本(変えない求めの後の許し、その時間切れ、lock の間の `activate` の後の許しと解除)を足した。
  - 注(2026-10-28、CP-M6-3 の前の直しの束の E2-3。作業者 FXR。judgment-log 73.1 の J-4054、J-4055): 行 1 の許した最大化と fullscreen の遷移は、同じ束の中で `along` の効果の後に、当てるときの STATE の規則で選ぶ(`bridge::Effect::StateTransitionByRules`)。前は `along` を当てる前の規則で選んだので、同じ答えの `SetAnimationRules` と `ResetDeclarations` がその操作の遷移に効かなかった(J-3840 の「クライアントの求めと同じ道」の規則の読みの時を改めた)。最小化は前から当てるときに選ぶ(`app::windows::visual`)。L2 は `app::policy::tests::tier3` の `the_commands_along_an_allowed_state_change_choose_its_transition`。

## 4. wire の見本(`proto/kokewm/policy/v1/testdata/tier3/`。Rust と C# が同じに読む)

- 形は段 2 の見本と同じ(m4-stage2-freeze 8、`crates/koke-policy/tests/tier2_fixtures.rs` の頭): `<名前>.json`(`about`、`direction`、`frames` か `recipe`、`cut`、`expect`)と、C# の試験が JSON から作る `<名前>.frames`(`KOKE_REGEN=1`)。足すキーは 1 つ: `"version": 2 | 3`(その流れのセッションの段。なければ 3)。読み手は Rust の `crates/koke-policy/tests/tier3_fixtures.rs` と C# の `Tier3FixtureTests`(K1、K3)。
- 期待の足し: to_policy の枠は、段 2 の要約に `"request": {"kind": "toplevel", "window", "action"}` と `"events": [...]` の要約を足す。from_policy の枠は `{"read": "commands" | "answer" | "image", "ui": 要約, "refused": [{"kind", "reason", "index"}]}`。UI の要約は「ノードの数、深さ、`ClientArea` の数、insets、原子と組の数(A3)、各操作を当てたか」で、文字のゴールデンの形(計画 3 の 49)は使わない(koke-ui を知らない koke-policy が読むため)。

| # | 名前 | 向き | 中身 | 期待(Rust と C#) |
|---|---|---|---|---|
| 1 | `toplevel-requests` | to_policy | Welcome(3)、丸ごとの World(窓 2、出力 2)、`Request.toplevel` を 6 つ: activate、close、`set_minimized(true)`、`set_maximized(false)`、`set_fullscreen { true, output 2 }`、`set_fullscreen { false }` | ホストはどれも SDK の型の toplevel の要求として読み、種類、窓、出力(なしを含む)が JSON のとおり |
| 2 | `toplevel-answers` | from_policy | `Answer { allow: true, along: [ActivateGroup] }`、`Answer { allow: false, along: [SetMinimized { transition }] }`、toplevel の要求への `ManageReply` | kokeWM は 3 つとも答えとして読む(種類の合わせと捨ては app の L2。3 章の 4) |
| 3 | `ui-declare-default`(A3 で改名。前の `ui-declare-builtin`) | from_policy | `ResetDeclarations`、`ui_declare`(既定のパッケージの木。計画 4.5 の形、insets 28/3/3/3、`default_package`、原子 2 つ(`focused`、`maximized`)、最大化と元に戻すの icon を `present` で分けた 2 つのノード、`focused` の `cases`、`animation = timed(100 ms)`) | 読み、断りなし。要約: ノード 8(外の箱、題の帯、文字、icon 4 つ、`ClientArea`)、深さ 3、`ClientArea` 1、原子 2、組 4。C# の既定のパッケージの出力とバイトで同じ(C-49) 注(2026-10-28、K6): ノードの ID は既定のパッケージの `DefaultDecoration` の SDK の構造の ID(前の 1–8 を改めた。`.frames` も作り直した)で、xunit `DefaultPackageTests` がバイトで同じことを見る |
| 4 | `ui-patch-ops` | from_policy | 3 の後に `ui_patch` で Replace、Insert、Remove、SetStyle(hover)、SetText、SetInsets と、知らない id を名指す Remove | 6 つを当て、知らない id は無視(決定 17。断りではない)。要約は後の木 |
| 5 | `ui-patch-atomic` | from_policy | 3 番目の操作が root を Remove する差分と、文字の葉に Insert する差分 | どちらも丸ごと断る(`UI`、`INVALID`、`index`)。木は前のまま(計画 4.3a の差分の当て) |
| 6 | `ui-depth` | from_policy | 作り方: 深さ 64 と 65 の鎖の木 | 64 は受け、65 は断る |
| 7 | `ui-limits` | from_policy | 作り方: 1 つの場所に 4096 と 4097 ノード、literal 4096 と 4097 バイト、1 つの場所の文字 64 KiB とその +1、差分の操作 1024 と 1025、`ClientArea` 0 と 2、`present` を持つ `ClientArea` の祖先、重なる id、id 0 | 上限の内は受け、外はその宣言を断る(`INVALID`)。総予算(4.11)の境は app の L2 で、ここに入れない(A3: overlay の `ClientArea` の行を外した) |
| 8 | `ui-non-finite` | from_policy | style に NaN の不透明度、+∞ の幅、-∞ の margin、範囲の外の有限の値(不透明度 2) | NaN と ±∞ は断る(クランプしない)。有限の範囲の外はクランプ(不透明度 1) |
| 9 | `ui-frame-1mib` | from_policy | 作り方: UI の上限の内の宣言(4096 ノードに `cases` と塗りの詰め物。文字は場所の 64 KiB の内)で、本体がちょうど 1,048,576 と 1,048,577 バイトの `ui_declare` | 1 MiB は両側が読み、意味の検査も通る。1 バイト越えは `TooLarge`(段 2 の見本 7 と同じ)。A3: literal の文字で埋める前の作り方は UI の上限(1 ノード 4 KiB、場所 64 KiB)に先に当たるので改めた(前の CP-M6-0 の見直しの P-16) |
| 10 | `declare-image` | from_policy | `declare_image`(2×2、scale120 180)、その鍵を名指す image のノードの `ui_declare`、`rgba` の長さが合わない `declare_image` | 1 つ目と 2 つ目は読み(鍵の検算は app の L2)、3 つ目は koke-policy の上限で断る(`IMAGE`、`INVALID`) |
| 11 | `unknown-enum-to-policy-tier3`、`unknown-enum-from-policy-tier3` | 両方 | to_policy: `UiEvent.kind = 9`。from_policy: `UiIcon = 9` の `ui_declare`、明示の 0 の `UiStateAtom` と `UiBlend` の `ui_declare`(A3) | from_policy は `BadEnum` でその FromPolicy を丸ごと捨てる(WARN、接続は保つ)。to_policy は段 2 の見本 4 の (a) のホストの規則のまま(事象の枠の扱いは K3 で今の C# と照らして書く)。注(2026-10-23、K3。J-3740): C# のホストは知らない `UiEventKind` の事象を、知らない種類の事象と同じく丸ごと捨てる(ポリシーに知らせない。事象は世界を持たないので Resync はしない) |
| 12 | `tier2-session-tier3` | from_policy、`"version": 2` | 段 2 のセッションの `Commands`(`SetGroup` と `ui_declare`)と `declare_image` | `ui_declare` と `declare_image` は段の外として断り(種類ごとに 1 回 WARN、切らない)、`SetGroup` は当てる |
| 13 | `ui-events` | to_policy | `Event.ui`(デコレーションの CLICK、左と右。A3: overlay の CLICK を外した)、`Event.images_evicted`(鍵 2 つ)、`Event.declarations_refused`(`UI`、`BUDGET`、`slot`)と(`UI`、`UNKNOWN_IMAGE`、`image`) | ホストは Custom の callback に (場所、窓、ノード、ボタン) を渡し、「送った」の表から 2 つの鍵を外し、`UNKNOWN_IMAGE` の宣言は画像を送り直して 1 回だけ宣言し直す(SDK の xunit。Rust は読みだけ) |
| 14 | `declare-cursor`(おまけを作るときだけ) | from_policy | 画像の look と木の look、3 つの scope、`brightness` 0 と 9 | 読み、`brightness` 9 は 8 にクランプ(スケッチ 7 章) |
| 14 注(K5) | `declare-cursor` | from_policy | 作った: `declare_image`、カーソル 3 つ(画像の look で全部、REPLACE、明るさ 0。木の look で app id foot の窓、DECORATE、明るさ 9。画像の look で UI のノードの hover、DECORATE、2.5)、忘れ 1 つと断り 4 つ(知らない画像、ClientArea のある木、NaN の明るさ、無限の hotspot)、`ResetDeclarations` と宣言し直し | 読み、明るさ 9 は 8 にクランプ、断りは `CURSOR` の `UNKNOWN_IMAGE` 1 つと `INVALID` 3 つ、Reset の後は 3 番だけ。要約のキー `"cursors"`(`tier3_fixtures.rs` の頭)。C# は `.frames` をバイトで作り直す(`Tier3FixtureTests`。SDK の型の往復は C5 まで飛ばす。注(2026-10-29、C5): 往復も回す(`UiWireReading` が `DeclareCursor` を読む)) |
| 15 | `ui-state-space`(A3) | from_policy | 原子 2 つ(`focused`、`UiMatcher { app_id, glob, "foot*" }`)の場所、`present` と `cases` と `insets_cases`(`maximized` の原子がないので断られる版と、`maximized` を足した版)、空間の外のビットが立った印、31 バイトの印、9 つの原子 | 読み、要約に原子と組の数。外のビット、31 バイト、9 つの原子、窓の状態でない原子の `insets_cases` は `INVALID` |
| 16 | `ui-rebuild`(A3) | 両方 | to_policy: `Event.ui_state { slot, window, atoms }`。from_policy: `ui_patch { slot, window, ops }`(`update_node` と `set_text`)と、窓の差分の `set_insets` | ホストは知らせを SDK の組み直しに渡す(xunit)。kokeWM は窓の差分を読み、窓の差分の `set_insets` を断る(`INVALID`) |
| 17 | `ui-animation`(A3) | from_policy | `animation`(`spring`、`timed`、`none`)、`animations`(同じ性質 2 つの版)、`bindings`(`Map`、`Clamp`、`Rubber`。`in0 == in1` の版)、track(segment 0 個、`repeat = 0`、30,001 ms) | 範囲の外の有限の値はクランプ、同じ性質の 2 つ、`in0 == in1`、segment 0 個、終わらない loop、長すぎる track は `INVALID` |
| 18 | `ui-aero`(A3) | from_policy | `fill` の 3 つ(単色、線形と放射のグラデーション、画面に留めた画像)、`backdrop`(`under_client` を root と子に)、`shadows`(空の包み、4 つ、5 つ)、`blend` の 4 つ、止め 1 つと 9 つと降順 | 読み。影 5 つ、止め 1 と 9、降順は `INVALID`。子の `under_client` は読む(kokeWM が無視して WARN。app の L2) |
| 19 | `ui-update-node`(A3) | from_policy | `update_node` の 3 つ(フィールドだけ、子を持つもの、知らない id) | 1 つ目を当て、2 つ目は差分ごと `INVALID`、3 つ目は無視 |
| 20 | `ui-rebuild-answer`(CP-M6-0) | from_policy | 3 の後に、`revision` の合う窓の差分(`rebuild_id` あり、空の `ops` の版も)、古い `revision` の窓の差分、`rebuild_id` のない窓の差分、古い `revision` の場所の差分 | 1 つ目は読み答えとして当てる(要約に `rebuild_id`)、古い `revision` の窓の差分は当てない(断りなし)、`rebuild_id` のない窓の差分は当てるが答えでない、古い場所の差分は `UI`、`STALE`、`slot` |
| 21 | `ui-state-revision`(CP-M6-0) | to_policy | `Event.ui_state { slot, window, atoms, revision, rebuild_id }` と `Event.ui { …, revision }` | ホストは知らせの `revision` と `rebuild_id` を答えに写し、今の revision でない `Event.ui` を callback に渡さない(SDK の xunit) |
| 22 | `ui-redeclare`(CP-M6-0) | from_policy | 3 の後に同じ `UiSlotId` で `space` と `rebuild_on` を変えた `ui_declare`(新しい `revision`)と、`revision` 0 の `ui_declare` | 1 つ目は読み、場所を置き換える(要約に新しい原子と組の数)。`revision` 0 は `INVALID` |
| 23 | `welcome-ui-limits`(2b の K4R) | to_policy | Welcome(3、`ui_limits { max_nodes: 4096 }`)、Welcome(3、65,536。後の kokeWM が上げた形)、Welcome(2、`ui_limits` なし) | どれも読み、要約は `{"welcome", "max_nodes"}`(知らせがなければ `max_nodes` はない)。ホストはその数で接続の UI を縛る(`WireMapping.NodeLimitOf`。知らせがなければ 4096。SDK の xunit `UiLimitsTests`) |

- 段 2 の見本(`testdata/tier2/`)は変えない。段 2 の見本 4 と 5 の読みは、段 3 のホストでも同じ(段 2 の接続で回す)。
- 注(2026-12-16、公開の前の名前の付け替え。ADR-031 の節「名前の付け替え」、judgment-log 152.9): 見本 18 のファイルは `testdata/tier3/ui-rich-paint.json` と `ui-rich-paint.frames` になった(`.frames` はバイトまで同じ。JSON は about の頭の語だけ)。表の `ui-aero` はこの日の前の名。xunit と koke-policy の見本の一覧も新しい名で、並びの位置が `ui-redeclare` の後に移った。

## 5. 凍結と互換の試験(K5)

- `proto/kokewm/policy/v1/frozen/tier3.binpb`(`protoc --include_imports --proto_path=proto --descriptor_set_out=tier3.binpb kokewm/policy/v1/policy.proto`)と README の行。`compatibility.rs` の `the_frozen_stages_are_in_the_schema_unchanged` の段に `tier3` を足し、`the_third_stage_keeps_the_second`(段 3 の記録が段 2 の記録を全部持つ)を足す。`Event` と `Command` の `102 to 199` の縮み(A3: `Event.ui_state = 101` を足したので `Event` も 102 から)は今の `a_reserved_range_shrinks_only_for_new_fields` の規則で通る(写しのスキーマでなく本物のスキーマで初めて縮む)。おまけを削ったときの `reserved 19;` と `DeclarationKind` の `reserved 4;` は凍った段に範囲を足すだけなので通る。
- 段 4 で `declare_cursor = 19` を足すときは、その番号を新しいフィールドが取るので縮みが通る(段 4 の計画で確かめる)。
- 注(2026-10-29、K5): 作った。`tier3.binpb` は K5 の木のスキーマ(1d75f7b に `DeclareCursor` を足した)の記述子(31,014 バイト)。`compatibility.rs` は `the_frozen_stages_are_in_the_schema_unchanged` に `tier3` を、`the_third_stage_keeps_the_second`(段 3 の記録が段 2 の記録を全部持つ。`Command` と `Event` の 100、101 はフィールドが取った)と `the_third_stage_holds_its_entries`(段 3 の入口の番号と名、`DeclarationKind` の 4、`Command` と `Event` の `reserved 102 to 199`)を足し、`a_change_that_breaks_a_stage_fails_the_check` に段 3 の 6 つの壊す変更(`DeclareCursor.brightness` を消す、番号を変える、型を変える、optional にする、`CURSOR_FORM_DECORATE` を消す、`Welcome.ui_limits` の名を変える)を足した。
- 最後の凍結は再関門 R の後(計画 7.5)。凍結の候補の後に段 3 の面を変えたら、`tier3.binpb` をその時のスキーマで作り直し、ADR-022 の追記に書く。
- 注(2026-11-07、K5 の最後の凍結。judgment-log 92.8 の J-5355–J-5360): **最後の凍結にした**(再関門 R と CP-M6-R の直しと監査の後、`m3` の bb8cf07a)。凍結の候補(aef7335b)の後の `proto/` の変更は d5ca51d の `policy.proto` の `DeclareCursor` の注の 1 つだけ(J-4661。記述子はソースの情報を持たないので入らない)で、見本 `testdata/tier3/` と `frozen/` は変わっていない。`tier3.binpb` を候補と同じ形(`protoc` 36.1、`--include_imports --proto_path=proto --descriptor_set_out`)で作り直し、候補とバイトまで同じ(31,014 バイト、SHA-256 `b91d97ed837fda94b615173064e8641ddd3782c5915c0b035daa5ad29fa31be5`)。候補をそのまま最後の凍結とし、ファイルは変えない。互換の試験は名で全部通った: Rust の `compatibility`(8)、`tier3_fixtures`(5)、`tier2_fixtures`(3)、`generated`(1)、C# の `check-cs.sh`(xunit 618。そのうち `Tier3FixtureTests` 46)、e2e の `nested_stages::` 4 本(`nested_tier2_host_on_tier3_compositor`、`nested_tier_switch_3_2_3`、`nested_tier_manual_failover_return`、`nested_stage1_host_is_refused`)と `nested_policy::` 10 本(`nested_policy_ui_hot_reload` を含む)、全部の段の `nested_stages::nested_tier3_host_on_tier2_compositor`(`scripts/tier2-subject.sh` の d6210da の合成器)。これからは段 3 の面を変えない(足すものは段 4)。

## 6. 互換の行列(計画 2.1 の 8、K5。S11 に M6 の列を足す)

### 6.1 段の選び

| ホスト(Hello) \ kokeWM | M4–M5b([1, 2]) | M6([2, 3]) |
|---|---|---|
| M3([1, 1]) | 1 | 断る(`SessionError::Version`。ホストはいないものとして FloatingPolicy、Supervisor の起こし直しも同じ答えで GiveUp に届く) |
| M4–M5b(2、1) | 2 | 2(行列の (i)) |
| M6(3、2) | 2(行列の (ii)) | 3 |
| 段 3 だけ(3、3) | 断る | 3 |

- 注(2026-10-29、K5): 表のとおりに作った(`PROTOCOL_VERSIONS` = [2, 3]、C# の `PolicySession.Speaks` = [2, 3])。M3 の行の kokeWM の答えは `SessionError::Version`(WARN `cutting the policy host … a policy speaks protocol versions 1, kokeWM 2 to 3`)。試験は `compatibility.rs` の `every_host_and_kokewm_of_m2_to_m6_talk_at_the_highest_stage_they_share`(M2、M3、M4–M5b、M6、段 3 だけのホスト × M3、M4–M5b、M6 の kokeWM)。

- 表そのものは `compatibility.rs` の `every_host_and_kokewm_of_m2_to_m4_talk_at_the_highest_stage_they_share` に M6 の列と行を足す(名は `..._of_m2_to_m6_...` に)。

### 6.2 行列の e2e と L2(計画 2.1 の 8 と PR-23 の行)

| 行 | 試験(案) | 層 |
|---|---|---|
| (i) 段 2 のホスト(M5b の SDK)× M6 の合成器 | `nested_stages::nested_tier2_host_on_tier3_compositor` | e2e |
| (ii) M6 のホスト × 段 2 の合成器(M5b の `main` のビルド) | `nested_stages::nested_tier3_host_on_tier2_compositor`。合成器は `scripts/tier1-subject.sh` と同じ形の `scripts/tier2-subject.sh`(M5b の `main` の commit を `git archive` で出してビルド。`KOKEWM_E2E_TIER2_BIN`) | e2e(全部の段の `#[ignore]`) |
| (iii) 段 3 → 2 → 3 の差し替え | `nested_stages::nested_tier_switch_3_2_3`(`KOKE_POLICY_HIGHEST_VERSION` を 3、2、3。UI の木が段 2 の Welcome で写しの既定の段(なければ非常の枠)に、カーソルが普通のカーソルに戻り、段 3 でまた宣言される。A3) | e2e と L2 |
| 手での退避からの戻り | `nested_tier_manual_failover_return` と L2 | e2e、L2 |
| 段 2 の接続の Welcome での戻し、旧 Custom の事象の破棄、段 2 に段 3 のどの命令も事象も送らない | `app::policy::tests::tier3::*`(L2) | L2 |
| 違う種類の答えと `along`、時間切れの後の答え | 3 章の 3、4 の L2 | L2 |
| 退避の間の画像と木の更新、戻った後の当て直し | `app::policy::tests::tier3::images_and_trees_while_handed_over` | L2 |

- 注(2026-10-29、K5): e2e を作った(`crates/kokewm/tests/e2e/nested_stages.rs`): (i) `nested_tier2_host_on_tier3_compositor`(`E2E_FULL`。M5b の SDK の代わりに今の既定のホストを `KOKE_POLICY_HIGHEST_VERSION=2` で段 2 に限る: M4 の (i) と同じ形。J-4618)、(ii) `nested_tier3_host_on_tier2_compositor`(`E2E_FULL_IGNORED`。合成器は `scripts/tier2-subject.sh` が M5b の最後のコミット d6210da を `git archive` でオフラインにビルドしたもの。`main` は M3-0 のままで M5b はまだ入っていないので、「M5b の `main` のビルド」は `main` に入る M5b の木と読んだ。J-4617。`KOKEWM_E2E_TIER2_BIN`)、(iii) `nested_tier_switch_3_2_3`(`E2E_FULL`。前の `nested_tier_switch_keeps_hidden_windows` を置き換えた。段 2 の Welcome で kokeWM の UI に戻り(INFO `kokeWM's own UI applies`)、段 3 でまた宣言され、隠れた窓は隠れたまま。既定のポリシーはカーソルを宣言しないので、カーソルは普通のまま)、手での退避からの戻り `nested_tier_manual_failover_return`(`E2E_FULL`)、`nested_policy::nested_policy_ui_hot_reload`(`E2E_FULL`。ホットリロードの 1 つの束で UI が 1 回だけ変わる)。L2 は `app::policy::tests::tier2::hosts_of_stages_3_then_2_then_3_lose_no_hidden_window`(前の 2 → 1 → 2 を置き換えた)と `a_host_of_the_first_stage_alone_is_refused_and_the_groups_stay`。

### 6.3 段 1 に依る今の試験の行き先(k = 2。5c089bc で数えた)

| 今のもの | 場所 | M6 で |
|---|---|---|
| `PROTOCOL_VERSIONS` = [1, 2] と試験 | `KP/session.rs:18, 502` | [2, 3] |
| ホストの範囲 [1, 2]、`KOKE_POLICY_HIGHEST_VERSION` の 1 と 2 | `CS/Koke.Policy.Host/PolicySession.cs:50`、`PolicyHost.cs:66, 154` | [2, 3]、2 と 3 |
| 段 1 の変換(`world_of_version_1`、`request_of_version_1`、`event_of_version_1`、`hidden_by_group` の段 1 の使い、World の変換の `#[allow(deprecated)]`)と C# の段 1 の写し(`WireMapping`、`Warmup` の `#pragma`) | `KP/tier.rs`、`KP/wire/convert.rs`、`CS/` | 外す(J-273)。`World.pointer` はスキーマに deprecated のまま残る(決定 5) |
| e2e `nested_stages::nested_stage1_host`(煙) | `scripts/e2e-tiers.sh:41` | 「段 1 のホストは断られ、FloatingPolicy が決め、合成器は落ちない」に書き直す(煙に残す)。名は `nested_stage1_host_is_refused` |
| e2e `nested_stages::nested_tier_switch_keeps_hidden_windows`(2 → 1 → 2) | `E2E_FULL` | (iii) の 3 → 2 → 3 に置き換える(隠れた窓の見方は 3 → 2 → 3 でも見る) |
| e2e `nested_tier2_host_on_tier1_compositor`、`scripts/tier1-subject.sh`、`KOKEWM_E2E_TIER1_BIN` | `E2E_FULL_IGNORED`、`scripts/check-gpu.sh:159, 169` | M6 のホスト [2, 3] と M3 の合成器 [1, 1] は重ならないので、(ii) の段 2 の合成器に替える(`tier2-subject.sh`)。段 1 の合成器の build は外す |
| 適合のベクトルの段 1 の筋書き(`conformance/*.json` で `"stage"` のないもの) | `crates/koke-policy/tests/conformance/vectors.rs:119` | 段 2 で迎えて回せるか(段 1 の World の形に依る期待がないか)を K3 で照らし、回せないものは凍った記録として残して回さない(開いた点。J-3370) |
| C# `TheHostSpeaksVersion1`、`AWelcomeWithAnyVersionTheHostSpeaksStartsThePolicyAtIt`(1–3) | `CS/Koke.Policy.Tests/SessionTests.cs:212` | 2–3 に |

- 注(2026-10-29、K5。J-4611–J-4613): 行ごとに: `PROTOCOL_VERSIONS` は [2, 3](`this_kokewm_speaks_versions_2_and_3`、`a_host_of_version_1_alone_is_refused`)。ホストは [2, 3]、`KOKE_POLICY_HIGHEST_VERSION` は 2 か 3。`tier::outgoing` の段 1 の変換と app の段 1 のホストを迎える道(群を `hidden_by_policy` に)を外した。**残した**: 契約の `World.pointer` と prost の変換の `#[allow(deprecated)]`、C# の `WireMapping` と `Warmup` の段 1 の世界のポインタの読み(kokeWM の [2, 3] は送らないので働かない。契約の型から外すと 30 ほどの構築と多くの試験の世界に及び、振る舞いは変わらない。J-4612)、C# の `TierGate` と `GenerationalPolicy` の版で分ける道(版の数の一般の道。xunit は明示の [1, 3] で回す)。e2e `nested_stage1_host` は `nested_stage1_host_is_refused`(煙。段 1 の Hello を書く sh の偽のホスト)、`nested_tier_switch_keeps_hidden_windows` は `nested_tier_switch_3_2_3`、`nested_tier2_host_on_tier1_compositor` と `scripts/tier1-subject.sh` は `nested_tier3_host_on_tier2_compositor` と `scripts/tier2-subject.sh` に。適合のベクトルの段 1 の 14 本は段 2 で回す形に書き直した(世界の `pointer` を後に続く `manage` の要求と `press` の段へ。`"stage": 2`。J-4613)。C# の `TheHostSpeaksVersions2And3`。

## 7. 開いた点

1. 作業者 2 の表との合わせ(`UiSlotId` の型、`UiDecoration.match` を `WindowMatch` にするか、スタイルの列挙の番号)。注(2026-10-23、A3): 閉じた(1.4、1.5。`UiSlotId` は uint32 の包み、`match` は `WindowMatch`)。
2. 適合のベクトルの段 1 の筋書き(6.3 の行)。K3。注(2026-10-23、K3。J-3747): 照らした。`"stage"` のない 14 本はどれも世界にポインタを持ち(段 1 の形)、`vectors.rs` の `stage_has` が段 2 では断るので、そのままでは段 2 で回せない。回すには世界のポインタを要求へ移し、期待を照らし直す(window-tags と monitor-return は段 1 の workspace の札に依る)。書き直すか凍った記録として残すかは段 1 を外す K5 が決める(回して確かめていない。推論)。
3. 3 章の 8(ホストが切れたときの待っている要求)を `app::policy` の今の道と照らす。K2。注(2026-10-24、K2): 照らした。`Failover::follow_primary` がホストの切れと GiveUp と手での退避で待っている要求の期限をその場にし、FloatingPolicy の答え(許す)がその場で当たる(`Activate` と同じ)。L2 `a_session_of_version_2_is_not_asked_and_a_cut_host_leaves_floating_the_answer`。
4. `UiEvent.button` の値の範囲(左、右、中だけか)を C# の作り手(K4)で使い道と照らす。
5. 注(2026-10-29、K5): 1 MiB を越える宣言の組の形(K4R の J-4034)。段 3 では契約を変えない(J-4614): 普通の宣言の組は 1 MiB に遠く(見本 3 の既定のパッケージの枠は 870 バイト、Aero の見本 18 は 808、宣言し直しの見本 22 は 1,759)、越える呼びは今のまま投げたことにする(J-3915)。分けて送る形が要ると分かれば、段 4 で `Commands.continues` を足す(段 3 の接続には送らないので段 3 を変えない)。

## 参照

- 計画 3 の 10–13、3 の 44–46、3 の 52、4.3、4.3a、4.10、4.11、5 章の K1–K5、12 の 6、12 の 21、12 の 26
- ADR-022 決定 1–5、12–17、20 と追記「M4 の段 2(凍結の候補)」の S1–S13
- `docs/design/m4-stage2-freeze.md`(8 章、9 章)、スケッチ 5 章、6 章、7 章
- judgment-log J-273、J-393、J-408、J-413、J-798、60 章(作業者 W0C)
