# Windows 安装版屏幕墙改造方案

本文只描述改造方法。实施时按文中的文件和步骤改，不要顺手重构远程桌面。

目标：在已经装进系统的 Windows 客户端里，远程窗口多一个固定标签「屏幕墙」。它把当前窗口里已经连上的远端画面按标签顺序排进格子，只显示画面。页面上可在 8 格和 16 格之间切换。8 格为 2 行 4 列，16 格为 4 行 4 列。

不做的事：

- 不新建连接，不调用 `session_start`，不改 Rust 连接、打洞、编码、加密。
- 不改 `flutter/windows/runner`、`res/msi`、`build.py`。安装包仍用现有脚本打。
- 不改 Mac、Linux、便携版、Web、移动端的行为。入口用 `isWindows && bind.mainIsInstalled()` 包住。
- 不把 `RemotePage` 嵌进格子。格子不接收键鼠，不放工具栏。
- 不把多路视频合成一路。每一格仍是原来那台机器已经在收的纹理。
- 超过当前格数的连接不显示。一台机器多显示器时，一格只画该标签当前显示器。

## 1. 现有结构

Windows 安装版看远端的界面是 Flutter，不是安装器。

| 作用 | 文件 |
|---|---|
| 远程窗口入口 | `flutter/lib/main.dart` 的 `WindowType.RemoteDesktop` |
| 窗口外壳 | `flutter/lib/desktop/screen/desktop_remote_screen.dart` |
| 一个标签一台机器 | `flutter/lib/desktop/pages/remote_tab_page.dart` 的 `ConnectionTabPage` |
| 单台画面、键鼠、工具栏 | `flutter/lib/desktop/pages/remote_page.dart` |
| 标签控制器 | `flutter/lib/desktop/widgets/tabbar_widget.dart` |
| 纹理 ID | `flutter/lib/models/desktop_render_texture.dart` 的 `TextureModel.getTextureId` |

`RemotePage` 的 `wantKeepAlive` 已是 `true`。切到屏幕墙后，原来的会话和纹理继续更新。格子再拿同一个 `textureId` 画一个 `Texture`。

`DesktopTabController.add` 会跳到新标签。屏幕墙不能走这个方法，否则每次插入都会把用户从正在看的机器上拽走。

多处把 `tab.page` 直接转成 `RemotePage`。屏幕墙的 page 不是 `RemotePage`，这些转换不先判断就会在选中、关窗、取会话列表时崩溃。

## 2. 新增文件

### 2.1 `flutter/lib/desktop/pages/screen_wall.dart`

纯函数，不依赖窗口，给测试用。

```dart
const kScreenWallTabKey = '__screen_wall__';

int screenWallCellCount(int mode) => mode == 16 ? 16 : 8;

/// 按标签原顺序取出远端页，丢掉屏幕墙自己，再截到当前格数。
List<T> screenWallTiles<T>(Iterable<T> tabs, bool Function(T) isRemote, int mode) {
  final n = screenWallCellCount(mode);
  return tabs.where(isRemote).take(n).toList();
}
```

标签 key 必须用 `kScreenWallTabKey`。不要用会和对端 ID 冲突的字符串。

### 2.2 `flutter/lib/desktop/pages/screen_wall_page.dart`

`StatefulWidget`，自己持有格数，默认 8。

状态：

- `int _mode`，只允许 8 或 16。从 `bind.mainGetLocalOption(key: 'screen-wall-slots')` 读。值为 `16` 时用 16，其它值用 8。
- 切换时 `bind.mainSetLocalOption(key: 'screen-wall-slots', value: '8' 或 '16')`，然后 `setState`。
- 这个 key 是本地选项，不是新的协议字段。不要改 `src/lang/template.rs`，不要给它做翻译。按钮文字就用 `8` 和 `16`。

布局：

- 顶部一条：两个按钮，当前模式高亮。
- 下面是 `Column`，行数 = 格数 / 4，每行一个 `Expanded`，行内 4 个 `Expanded`。
- 数据来自 `widget.tabController.state`（`Obx`）。调用 `screenWallTiles`，判定条件是 `tab.page is RemotePage`。
- 有远端的格子画画面，没有的格子是黑底。

单格内容，只此三项：

1. 底栏文字：对端 ID，即该 `RemotePage.id`。
2. 画面：`ffi.textureModel.getTextureId(display)`。`display` 用 `ffi.ffiModel.pi.currentDisplay`。若该值等于 `kAllDisplayValue`，用 `0`。`textureId.value >= 0` 且 `ffi.imageModel.useTextureRender == true` 时，放 `Texture(textureId: textureId.value, filterQuality: FilterQuality.low)`，外包 `FittedBox` / `SizedBox.expand`，按比例放进格子。
3. 纹理还没建好，或没开纹理渲染：黑底加对端 ID，不要去画 `ImagePainter`，也不要嵌入 `RemotePage`。

格子外包 `IgnorePointer`，不挂 `Listener`、`Focus`、工具栏。

不要在这个页面里 `setCurSessionId`，不要 `session_start`。

## 3. 改现有文件

### 3.1 `flutter/lib/desktop/widgets/tabbar_widget.dart`

在 `DesktopTabController` 上加一个方法，插入屏幕墙且不改变当前选中的远端标签：

```dart
void insertScreenWall(TabInfo tab) {
  if (!isDesktop) return;
  if (state.value.tabs.any((e) => e.key == tab.key)) return;
  state.update((val) {
    val!.tabs.insert(0, tab);
    val.selected += 1;
  });
  state.value.scrollController.itemCount = state.value.tabs.length;
}
```

只在下标 0 插入。已有选中下标加 1，用户仍停在原来的远端标签上。已存在同一 key 时直接返回。

`jumpToByKeyAndDisplay`（约第 186 行）里，非摄像头分支在 `as RemotePage` 之前判断 `tab.page is! RemotePage`，是就 `continue`。

### 3.2 `flutter/lib/desktop/pages/remote_tab_page.dart`

增加一个私有方法，统计真正的远端标签数，关窗、连接计数、新窗口尺寸都用它，不用 `tabController.length`：

```dart
int get _remoteCount => tabController.state.value.tabs
    .where((t) => t.page is RemotePage)
    .length;

bool get _showScreenWall => isWindows && bind.mainIsInstalled();
```

插入屏幕墙的时机：

- 构造函数里，第一个 `RemotePage` 加完之后，若 `_showScreenWall`，调用 `_ensureScreenWall()`。
- `_remoteMethodHandler` 处理 `kWindowEventNewRemoteDesktop`、把新 `RemotePage` 加进标签之后，再调一次 `_ensureScreenWall()`。`insertScreenWall` 已有 key 会自己返回。

`_ensureScreenWall()` 构造 `TabInfo`：

- `key`: `kScreenWallTabKey`
- `label`: `Screen Wall`（英文常量，不加翻译 key）
- `closable`: `false`
- `page`: `ScreenWallPage(tabController: tabController)`
- 图标可用 `Icons.grid_view`

然后 `tabController.insertScreenWall(...)`。

必须改掉的 `as RemotePage` 和计数：

| 位置 | 现在 | 改成 |
|---|---|---|
| `onSelected`，约第 68 行 | 直接把 `widget(id)` 当 `RemotePage` 并 `setCurSessionId` | `widget(id) is! RemotePage` 时什么都不做，尤其不要 `setCurSessionId` |
| 右键，约第 202 行 | `page as RemotePage` | 不是 `RemotePage` 就 return |
| `_tabMenuBuilder`，约第 248 行 | 同上 | 同上。右键已挡住时这里仍要判断 |
| `handleWindowCloseButton`，约第 394 行 | `connLength = tabController.length` | 改用 `_remoteCount`。只有屏幕墙时 `_remoteCount == 0`，直接关窗口，不要拿屏幕墙的 key 去弹审计框 |
| `_update_remote_count`，约第 421 行 | `tabController.length` | `_remoteCount` |
| 新连接 `prePeerCount`，约第 439 行 | `tabController.length` | `_remoteCount` |
| `kWindowEventGetRemoteList`，约第 504 行 | 所有 tab key 拼成逗号串 | 去掉 `kScreenWallTabKey` |
| `kWindowEventGetSessionIdList`，约第 508 行 | 每个 page 都 `as RemotePage` | 只映射 `page is RemotePage` 的项 |
| `kWindowEventGetCachedSessionData`，约第 520 行 | `as RemotePage` | 不是 `RemotePage` 就走现有 catch，返回空 |
| `kWindowEventRemoteWindowCoords`，约第 533 行 | 选中页 `as RemotePage` | 选中的是屏幕墙时直接 `return` |
| `_RelativeMouseModeHint`，约第 582 行 | 已有 `is! RemotePage` | 保持不动 |

`onRemoveId` 在标签被关时会 `ConnectionTypeState.delete(id)`。屏幕墙 `closable: false`，正常路径关不掉。若 key 仍进了 `onRemoveId`，key 等于 `kScreenWallTabKey` 时直接 return，不要把它当对端 ID 清理。

## 4. 行为细则

- 格子顺序等于标签栏从左到右的 `RemotePage` 顺序，屏幕墙固定在下标 0，不占格子。
- 8 格取前 8 个，16 格取前 16 个。不足的位置留黑格。多出来的连接仍在各自标签里，屏幕墙不显示。
- 关掉某一台的原标签后，那一格消失，后面的格子前移，空位补在最后。这由 `Obx` 读 `tabs` 自然完成，不要另做一份连接列表。
- 屏幕墙没有关闭按钮。关掉远程窗口仍由现有关窗逻辑结束全部会话。
- 选中屏幕墙时不抢键盘。原来的 `RemotePage` 还在树上（`wantKeepAlive`），但当前 session 不要被设成任意一台。
- 便携版 `mainIsInstalled()` 为 false，不插入屏幕墙，上面的类型判断不会碰到非 `RemotePage`。Mac / Linux 同样不插入。

## 5. 依赖

不新增 Dart 包，不改 `flutter/pubspec.yaml`，不新增 Rust crate。

本机要能编过 Windows x64 安装版，工具版本与 CI（`.github/workflows/flutter-build.yml`）对齐：

| 工具 | 版本 / 要求 |
|---|---|
| Git | 克隆时带子模块（`hbb_common`） |
| Visual Studio 2022 | 「使用 C++ 的桌面开发」，含 MSVC 和 Windows 10 SDK |
| Rust | 1.75。`rustup default 1.75.0` |
| Flutter | 3.24.5，x64。`flutter\bin` 加入 PATH |
| 自建引擎 | 把 `https://github.com/rustdesk/engine/releases/download/main/windows-x64-release.zip` 解压覆盖到 Flutter SDK 的 `bin\cache\artifacts\engine\windows-x64-release\`。不覆盖的话纹理渲染和安装版不一致，屏幕墙会黑屏 |
| LLVM / Clang | 15.0.6。`LIBCLANG_PATH` 指向其 `bin` |
| vcpkg | 提交 `9e593bb18ea69cc5095e012465dcd675a822ed0d`，设置 `VCPKG_ROOT` |
| Python | 3.12，用于 `build.py` 和 MSI 的 `preprocess.py` |
| NuGet | 打 MSI 时用。WiX v4 由 `nuget restore` 拉下，不必单独装 WiX |

vcpkg 只做一次。在仓库根目录：

```bat
vcpkg install --triplet x64-windows-static
```

它会编 libvpx、libyuv、opus、aom、ffmpeg。第一次需要几小时和几十 GB 磁盘。之后不要换 triplet，不要改 `vcpkg.json` 的 baseline。

系统打开「开发人员模式」，否则 Flutter 在 Windows 上建插件符号链接会失败。

代码签名不是这次改造的依赖。不签名的 MSI 可以安装，SmartScreen 会提示。

## 6. 测试

### 6.1 自动化

测试只放 `flutter/test/screen_wall_test.dart`。CI 只跑这个目录。不要加 `@TestOn('browser')`，不要测私有状态，不要起窗口。

断言这些纯函数：

- `screenWallCellCount(8)` 为 8，`screenWallCellCount(16)` 为 16，其它整数落到 8。
- 输入里夹着屏幕墙 key 时，`screenWallTiles` 丢掉它，顺序与剩余项一致。
- 9 个远端在 8 格模式下只留下前 8 个；3 个远端在 16 格模式下留下 3 个。

运行：

```bat
cd flutter
flutter test test/screen_wall_test.dart
```

改动了 `tabbar_widget.dart` 后，再跑一次该目录里已有的 desktop 测试（若有）。没有覆盖到类型转换的，不要为了这次改造新造一套 widget 测试框架。

### 6.2 手工（必须用 MSI 装出来的程序）

`build.py` 打出的 `rustdesk-*-install.exe` 不会让 `mainIsInstalled()` 变成真，屏幕墙不会出现。验收用第 7 节的 MSI。

1. 安装后打开主界面，连 1 台。远程窗口最左是「Screen Wall」，选中的仍是那一台。格子 1 有画面，其余 7 格是黑的。
2. 再连到 8 台。屏幕墙按标签顺序填满 8 格。切到某一台标签，键鼠仍只作用在那一台。
3. 在屏幕墙点 `16`。变成 4 行 4 列，已有的 8 路仍在前 8 格，后 8 格为空。关掉程序再打开，仍是 16。点回 `8` 后只显示前 8 格。
4. 在屏幕墙上敲键盘、移动鼠标，远端没有输入。没有工具栏。
5. 关掉其中一台的标签，对应格子消失，后面的前移。连接数显示不含屏幕墙。
6. 只剩屏幕墙时关窗口，窗口关掉，不弹出把 `__screen_wall__` 当成对端的对话框。
7. 便携包或未安装直接跑 Release 目录里的 exe：远程窗口没有屏幕墙，原标签行为与改前一致。

已知限度，测到了记下来，不要加状态去修：

- 只显示前 8 或前 16 路。
- 一格一个连接的当前显示器，不拆多屏。
- 关掉纹理渲染时格子只有 ID，没有画面。
- 8 路或 16 路同时解码，带宽和 CPU 与开同样数量的标签相同。

## 7. 构建

在仓库根目录，x64，与官方 Windows 构建参数一致：

```bat
python build.py --flutter --hwcodec --vram
```

这一步产出：

- `target\release\librustdesk.dll`
- `flutter\build\windows\x64\runner\Release\` 下的 `rustdesk.exe` 和依赖
- 若没加 `--skip-portable-pack`，根目录还有 `rustdesk-<版本>-install.exe`。那是自解压包，不是本次要验收的安装包。

打 MSI 前把 Release 目录准备好（CI 里这个目录叫 `./rustdesk`）。本地把 `flutter\build\windows\x64\runner\Release` 整目录拷到一个文件夹，下文称为 `rustdesk`。然后：

```bat
pushd res\msi
python preprocess.py --arp -d <rustdesk 目录的绝对路径>
nuget restore msi.sln
msbuild msi.sln -p:Configuration=Release -p:Platform=x64 /p:TargetVersion=Windows10
popd
```

产物：`res\msi\Package\bin\x64\Release\en-us\Package.msi`。

安装这个 MSI，再按第 6.2 节验收。卸载用「应用和功能」里的卸载项，不要只删目录。

之后每次改 Dart 都要重跑 `python build.py --flutter --hwcodec --vram`，再重打 MSI。只改格子算法时可以先 `flutter test`，但装进系统的验收仍然要新的 MSI。不要改 Rust 就不要为了屏幕墙去动 vcpkg 或 Flutter 引擎。

## 8. 回归面

行为会变的现有路径，只有 Windows 安装版的远程窗口：

- `ConnectionTabPage` 多一个不可关闭的标签，选中它时不设置当前 session。
- 关窗、远程计数、新窗口尺寸、`GetRemoteList`、`GetSessionIdList` 不再把这个标签算成一台连接。
- `jumpToByKeyAndDisplay` 遇到这个标签会跳过。

便携版、其它操作系统、文件传输、摄像头、端口转发、终端标签不插入屏幕墙，原路径保持原样。Rust 的 `client.rs`、`rendezvous_mediator.rs`、`server/connection.rs` 不改。
