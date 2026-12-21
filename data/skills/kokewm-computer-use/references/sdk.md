<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# SDK リファレンス

`/usr/lib/kokewm/agent-sdk/Koke.Agent.Sdk.dll` を参照する。.NET 11 が必要で、ほかの依存はない。各メンバーの説明は同じ場所の `Koke.Agent.Sdk.xml` にある。

## REPL で使う

`#r` と top-level の `await` に対応した C# REPL で、[repl-session.csx](../samples/repl-session.csx) を上から順に実行する。REPL は kokeWM に含まれない。

権限は `KokeAgent` の接続に結び付く。変数を保持している間は続けて使え、REPL を終了すると失われる。変数を作り直すと、許可も取り直しになる。

REPL がない環境では、[window-task](../samples/window-task/Program.cs) をビルドして使う。1 本の接続を保ったまま、標準入力のコマンドで観測と操作を繰り返せる。

```sh
cp -r /usr/share/kokewm/skills/kokewm-computer-use/samples/window-task .
dotnet run --project window-task -- 00000001.1
```

## 接続と申請

```csharp
var agent = await KokeAgent.ConnectAsync(AgentEndpoint.Host());
var target = AgentTarget.Window("00000001.1");
var screen = await agent.RequestScreenAsync(target);
var input = await agent.RequestInputAsync(target);
```

| 接続先 | 用途 |
|---|---|
| `AgentEndpoint.Host()` | ユーザーのデスクトップ |
| `AgentEndpoint.Session(id)` | 専用セッション |
| `AgentEndpoint.Stdio()` | `kokectl agent run` の中。`Console.WriteLine` は標準エラーに出る |

- `RequestScreenAsync` と `RequestInputAsync` は、許可されて使えるようになるまで待つ。`CancellationToken` で取り消すと申請も取り下げる。
- 拒否と時間切れでは `AgentErrorCode.RequestEnded` になる。
- 観測 ID を使った操作には、同じ `KokeAgent` で同じ対象の `screen` と `input` が必要。
- 権限の残り時間は `ExpiresAt` で分かる。`DisposeAsync` で返却する。

## 観測と操作

```csharp
var seen = await screen.ObserveAsync();
await File.WriteAllBytesAsync("window.png", seen.Png);
await input.ClickAsync(seen.At(420, 180));
await input.TypeAsync("hello");
await input.ChordAsync([Key.LeftCtrl, Key.S]);
var settled = await screen.WaitForQuietAsync(TimeSpan.FromMilliseconds(400));
```

| メンバー | 内容 |
|---|---|
| `seen.At(x, y)` | 画像のピクセル。観測後に表示が変わっていれば、入力は送られない |
| `seen.At(x, y, width, height)` | 縮小して見た画像での位置 |
| `seen.At(x, y) with { RequireUnchanged = true }` | 時計や動画の変化も含め、少しでも変わっていれば拒否する |
| `new LogicalPoint(x, y)` | 論理ピクセル。観測との照合はしない |
| `seen.Windows` | 観測に含まれるウィンドウ |

- `ClickAsync` `ScrollAtAsync` `ChordAsync` は一度に送られ、押したままの状態を残さない。`ButtonAsync` と `KeyAsync` は押下と解放を自分で対応させる。
- `DragAsync` は途中で失敗すると、ドロップせずに `input` を返却する。
- `TypeAsync` は 247 文字ごとに分けて送る。途中で失敗すると、前半だけ入力されていることがある。
- `WaitForQuietAsync` と `WaitForChangeAsync` は時間切れでも例外にならない。戻り値の `Reason` を見る。

## エラー

失敗は `AgentException` になり、`Code` で判別する。SDK は再試行も再申請もしない。

```csharp
try
{
    await input.ClickAsync(seen.At(420, 180));
}
catch (AgentException e) when (e.Code == AgentErrorCode.StaleObservation)
{
    seen = await screen.ObserveAsync();
    // 画像を見て位置を決め直す。同じ座標をそのまま使わない
}
```

`OutcomeUnknown` は、操作が実行されたか分からないことを示す。送り直さずに観測する。操作の取り消しも、送信済みの入力は戻さない。

## 専用セッション

```csharp
await using var session = await AgentSession.CreateAsync(new() { Backend = SessionBackend.Headless });
await session.LaunchAsync("foot", []);
await using var agent = await session.ConnectAsync();
await using var screen = await agent.RequestScreenAsync(AgentTarget.Desktop);
```

- `CreateAsync` で作ったセッションは、`DisposeAsync` かプロセスの終了で終わる。
- `AttachAsync` で接続したセッションは、`DisposeAsync` の後も続く。終わらせるには `CloseAsync` を呼ぶ。
- 専用セッションの機能は `/usr/bin/kokectl` を使うため、`kokectl agent run` の中では動かない。

[desktop-task](../samples/desktop-task/Program.cs) は、アプリを専用セッションで起動して画像を保存する例。
