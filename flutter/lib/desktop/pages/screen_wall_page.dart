import 'dart:convert';

import 'package:flutter/gestures.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_hbb/common.dart';
import 'package:flutter_hbb/consts.dart';
import 'package:flutter_hbb/desktop/pages/remote_page.dart';
import 'package:flutter_hbb/desktop/pages/screen_wall.dart';
import 'package:flutter_hbb/desktop/widgets/tabbar_widget.dart';
import 'package:flutter_hbb/models/model.dart';
import 'package:flutter_hbb/models/platform_model.dart';
import 'package:flutter_hbb/models/state_model.dart';
import 'package:flutter_hbb/utils/image.dart';
import 'package:get/get.dart';

const _slotOptionKey = 'screen-wall-slots';

final RxInt screenWallSlotMode = 12.obs;
var _screenWallSlotLoaded = false;

void ensureScreenWallSlotMode() {
  if (_screenWallSlotLoaded) return;
  _screenWallSlotLoaded = true;
  final stored = bind.mainGetLocalOption(key: _slotOptionKey);
  screenWallSlotMode.value = screenWallSlotModeOf(stored);
}

void setScreenWallSlotMode(int mode) {
  final next = screenWallSlotModeOf('$mode');
  bind.mainSetLocalOption(key: _slotOptionKey, value: '$next');
  screenWallSlotMode.value = next;
}

class ScreenWallPage extends StatefulWidget {
  const ScreenWallPage({Key? key, required this.tabController})
      : super(key: key);

  final DesktopTabController tabController;

  @override
  State<ScreenWallPage> createState() => _ScreenWallPageState();
}

class _ScreenWallPageState extends State<ScreenWallPage> {
  static const _line = 1.0;
  static const _idLine = 10.0;

  final FocusNode _focusNode = FocusNode(debugLabel: 'screenWallFocus');
  int _popupIndex = -1;
  Offset? _popupOffset;
  Size? _popupSize;
  bool _firstArmed = false;
  bool _toolbarCollapsed = false;
  String _downButton = 'left';
  List<TabInfo> _tiles = [];

  @override
  void initState() {
    super.initState();
    ensureScreenWallSlotMode();
    ensureScreenWallSyncMode();
    ensureScreenWallMouseMode();
  }

  @override
  void dispose() {
    _focusNode.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return Obx(() {
      final mode = screenWallSlotMode.value;
      final syncMode = screenWallSyncMode.value;
      final columns = screenWallColumns(mode);
      final rows = screenWallCellCount(mode) ~/ columns;
      _tiles = screenWallTiles<TabInfo>(
        widget.tabController.state.value.tabs,
        (tab) => tab.page is RemotePage,
        mode,
      );
      if (syncMode != 1) {
        _popupIndex = -1;
        _popupOffset = null;
        _popupSize = null;
      }
      if (syncMode != 2) _firstArmed = false;
      return Focus(
        focusNode: _focusNode,
        autofocus: true,
        onKeyEvent: _onKey,
        child: LayoutBuilder(builder: (context, constraints) {
          return Stack(
            children: [
              _grid(_tiles, rows, columns, syncMode),
              if (syncMode == 1 && _popupIndex >= 0)
                _popup(constraints.biggest),
              _toolbar(),
            ],
          );
        }),
      );
    });
  }

  Widget _toolbar() {
    return Align(
      alignment: Alignment.topCenter,
      child: Material(
        elevation: 2,
        color: Theme.of(context).colorScheme.surface,
        child: _toolbarCollapsed
            ? IconButton(
                tooltip: translate('Show Toolbar'),
                icon: const Icon(Icons.expand_more, size: 20),
                onPressed: () => setState(() => _toolbarCollapsed = false),
              )
            : Row(
                mainAxisSize: MainAxisSize.min,
                children: [
                  PopupMenuButton<String>(
                    tooltip: translate('Display Settings'),
                    icon: const Icon(Icons.tv, size: 20),
                    onSelected: (value) {
                      if (value == 'sync1') setScreenWallSyncMode(1);
                      if (value == 'sync2') setScreenWallSyncMode(2);
                      if (value == 'mouse1') setScreenWallMouseMode(1);
                      if (value == 'mouse2') setScreenWallMouseMode(2);
                      if (value == 'mouse3') setScreenWallMouseMode(3);
                      if (value == 'slot6') setScreenWallSlotMode(6);
                      if (value == 'slot12') setScreenWallSlotMode(12);
                      if (value == 'slot16') setScreenWallSlotMode(16);
                    },
                    itemBuilder: (context) => [
                      PopupMenuItem(
                        enabled: false,
                        child: Text(translate(
                            'Screen wall keyboard and mouse sync')),
                      ),
                      CheckedPopupMenuItem(
                        value: 'sync1',
                        checked: screenWallSyncMode.value == 1,
                        child: Text(translate('Mode 1')),
                      ),
                      CheckedPopupMenuItem(
                        value: 'sync2',
                        checked: screenWallSyncMode.value == 2,
                        child: Text(translate('Mode 2')),
                      ),
                      const PopupMenuDivider(),
                      PopupMenuItem(
                        enabled: false,
                        child: Text(translate('Screen wall mouse mode')),
                      ),
                      CheckedPopupMenuItem(
                        value: 'mouse1',
                        checked: screenWallMouseMode.value == 1,
                        child: Text(translate('Normal mode')),
                      ),
                      CheckedPopupMenuItem(
                        value: 'mouse2',
                        checked: screenWallMouseMode.value == 2,
                        child: Text(translate('YOLO correction')),
                      ),
                      CheckedPopupMenuItem(
                        value: 'mouse3',
                        checked: screenWallMouseMode.value == 3,
                        child: Text(translate('YOLO correction only')),
                      ),
                      const PopupMenuDivider(),
                      CheckedPopupMenuItem(
                        value: 'slot6',
                        checked: screenWallSlotMode.value == 6,
                        child: const Text('6'),
                      ),
                      CheckedPopupMenuItem(
                        value: 'slot12',
                        checked: screenWallSlotMode.value == 12,
                        child: const Text('12'),
                      ),
                      CheckedPopupMenuItem(
                        value: 'slot16',
                        checked: screenWallSlotMode.value == 16,
                        child: const Text('16'),
                      ),
                    ],
                  ),
                  Obx(() {
                    final fullscreen = stateGlobal.fullscreen.isTrue;
                    return IconButton(
                      tooltip: translate(
                          fullscreen ? 'Exit Fullscreen' : 'Fullscreen'),
                      icon: Icon(
                        fullscreen ? Icons.fullscreen_exit : Icons.fullscreen,
                        size: 20,
                      ),
                      onPressed: () => stateGlobal.setFullscreen(!fullscreen),
                    );
                  }),
                  IconButton(
                    tooltip: translate('Hide Toolbar'),
                    icon: const Icon(Icons.expand_less, size: 20),
                    onPressed: () => setState(() => _toolbarCollapsed = true),
                  ),
                ],
              ),
      ),
    );
  }

  Widget _grid(List<TabInfo> tiles, int rows, int columns, int syncMode) {
    return ColoredBox(
      color: Colors.white,
      child: Padding(
        padding: const EdgeInsets.all(_line),
        child: Column(
          children: [
            for (var r = 0; r < rows; r++)
              Expanded(
                child: Padding(
                  padding: EdgeInsets.only(top: r == 0 ? 0 : _line),
                  child: Row(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      for (var c = 0; c < columns; c++)
                        Expanded(
                          child: Padding(
                            padding: EdgeInsets.only(left: c == 0 ? 0 : _line),
                            child: _cell(tiles, r * columns + c, syncMode),
                          ),
                        ),
                    ],
                  ),
                ),
              ),
          ],
        ),
      ),
    );
  }

  Widget _cell(List<TabInfo> tiles, int index, int syncMode) {
    final page = index < tiles.length ? tiles[index].page : null;
    final remote = page is RemotePage ? page : null;
    final armed = syncMode == 2 && index == 0 && _firstArmed;
    Widget picture = remote == null
        ? const ColoredBox(color: Colors.black)
        : _surface(remote, interactive: syncMode == 2 && index == 0 && armed);
    if (remote != null && (syncMode == 1 || (syncMode == 2 && index == 0))) {
      picture = Listener(
        onPointerDown: (e) {
          if (e.buttons != kMiddleMouseButton) return;
          _focusNode.requestFocus();
          setState(() {
            if (syncMode == 1) {
              _popupIndex = index;
              _popupOffset = null;
              _popupSize = null;
            } else {
              _firstArmed = true;
            }
          });
        },
        child: picture,
      );
    } else if (remote != null) {
      picture = IgnorePointer(child: picture);
    }
    final body = Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Expanded(child: picture),
        GestureDetector(
          behavior: HitTestBehavior.opaque,
          onDoubleTap: remote == null
              ? null
              : () => widget.tabController.jumpToByKey(remote.id),
          child: SizedBox(
            height: _idLine,
            width: double.infinity,
            child: ColoredBox(
              color: Colors.white,
              child: Center(
                child: Text(
                  remote == null ? '' : _wallLabel(remote.id),
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: const TextStyle(
                    color: Colors.black,
                    fontSize: 9,
                    height: 1,
                  ),
                ),
              ),
            ),
          ),
        ),
      ],
    );
    if (!armed) return body;
    return DecoratedBox(
      decoration: BoxDecoration(
        border: Border.all(color: const Color(0xFF0071FF), width: 2),
      ),
      child: body,
    );
  }

  String _wallLabel(String peerId) {
    final alias = bind.mainGetPeerOptionSync(id: peerId, key: 'alias');
    return alias.isEmpty ? peerId : alias;
  }

  Widget _popup(Size pageSize) {
    if (_popupIndex < 0 || _popupIndex >= _tiles.length) {
      return const SizedBox.shrink();
    }
    final page = _tiles[_popupIndex].page;
    if (page is! RemotePage) return const SizedBox.shrink();
    final fallback = Size(pageSize.width * 0.6, pageSize.height * 0.6);
    final raw = _popupSize ?? fallback;
    final popupSize = Size(
      raw.width.clamp(pageSize.width < 240 ? pageSize.width : 240.0, pageSize.width)
          .toDouble(),
      raw.height
          .clamp(pageSize.height < 160 ? pageSize.height : 160.0, pageSize.height)
          .toDouble(),
    );
    final origin = _popupOffset ??
        Offset(
          (pageSize.width - popupSize.width) / 2,
          (pageSize.height - popupSize.height) / 2,
        );
    final pos = screenWallClampPopup(origin, pageSize, popupSize);
    return Positioned(
      left: pos.dx,
      top: pos.dy,
      width: popupSize.width,
      height: popupSize.height,
      child: DecoratedBox(
        decoration: BoxDecoration(
          color: Colors.black,
          border: Border.all(color: Colors.white, width: 2),
          boxShadow: const [
            BoxShadow(
              color: Color(0x99000000),
              blurRadius: 24,
              spreadRadius: 2,
              offset: Offset(0, 8),
            ),
          ],
        ),
        child: Stack(
          fit: StackFit.expand,
          children: [
            Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                SizedBox(
                  height: 18,
                  child: ColoredBox(
                    color: const Color(0xFF1E1E1E),
                    child: Row(
                      children: [
                        Expanded(
                          child: GestureDetector(
                            behavior: HitTestBehavior.opaque,
                            onPanUpdate: (details) {
                              setState(() {
                                _popupOffset = screenWallClampPopup(
                                  pos + details.delta,
                                  pageSize,
                                  popupSize,
                                );
                              });
                            },
                            child: MouseRegion(
                              cursor: SystemMouseCursors.move,
                              child: Padding(
                                padding:
                                    const EdgeInsets.symmetric(horizontal: 8),
                                child: Align(
                                  alignment: Alignment.centerLeft,
                                  child: Text(
                                    _wallLabel(page.id),
                                    maxLines: 1,
                                    overflow: TextOverflow.ellipsis,
                                    style: const TextStyle(
                                      color: Colors.white,
                                      fontSize: 11,
                                      height: 1.0,
                                    ),
                                  ),
                                ),
                              ),
                            ),
                          ),
                        ),
                        GestureDetector(
                          behavior: HitTestBehavior.opaque,
                          onTap: _closePopup,
                          child: const Padding(
                            padding: EdgeInsets.symmetric(horizontal: 4),
                            child: Icon(
                              Icons.close,
                              size: 14,
                              color: Colors.white,
                            ),
                          ),
                        ),
                      ],
                    ),
                  ),
                ),
                Expanded(child: _surface(page, interactive: true)),
              ],
            ),
            _resizeHandle(pageSize, pos, popupSize,
                left: 0, top: 8, bottom: 8, width: 8,
                cursor: SystemMouseCursors.resizeLeftRight, edgeLeft: true),
            _resizeHandle(pageSize, pos, popupSize,
                right: 0, top: 8, bottom: 8, width: 8,
                cursor: SystemMouseCursors.resizeLeftRight, edgeRight: true),
            _resizeHandle(pageSize, pos, popupSize,
                top: 0, left: 8, right: 8, height: 4,
                cursor: SystemMouseCursors.resizeUpDown, edgeTop: true),
            _resizeHandle(pageSize, pos, popupSize,
                bottom: 0, left: 8, right: 8, height: 8,
                cursor: SystemMouseCursors.resizeUpDown, edgeBottom: true),
            _resizeHandle(pageSize, pos, popupSize,
                left: 0, top: 0, width: 12, height: 12,
                cursor: SystemMouseCursors.resizeUpLeftDownRight,
                edgeLeft: true, edgeTop: true),
            _resizeHandle(pageSize, pos, popupSize,
                right: 0, top: 0, width: 12, height: 12,
                cursor: SystemMouseCursors.resizeUpRightDownLeft,
                edgeRight: true, edgeTop: true),
            _resizeHandle(pageSize, pos, popupSize,
                left: 0, bottom: 0, width: 12, height: 12,
                cursor: SystemMouseCursors.resizeUpRightDownLeft,
                edgeLeft: true, edgeBottom: true),
            _resizeHandle(pageSize, pos, popupSize,
                right: 0, bottom: 0, width: 12, height: 12,
                cursor: SystemMouseCursors.resizeUpLeftDownRight,
                edgeRight: true, edgeBottom: true),
          ],
        ),
      ),
    );
  }

  Widget _resizeHandle(
    Size page,
    Offset pos,
    Size size, {
    double? left,
    double? right,
    double? top,
    double? bottom,
    double? width,
    double? height,
    required MouseCursor cursor,
    bool edgeLeft = false,
    bool edgeRight = false,
    bool edgeTop = false,
    bool edgeBottom = false,
  }) {
    return Positioned(
      left: left,
      right: right,
      top: top,
      bottom: bottom,
      width: width,
      height: height,
      child: MouseRegion(
        cursor: cursor,
        child: GestureDetector(
          behavior: HitTestBehavior.opaque,
          onPanUpdate: (details) {
            final next = screenWallResizePopup(
              pos: pos,
              size: size,
              page: page,
              delta: details.delta,
              left: edgeLeft,
              right: edgeRight,
              top: edgeTop,
              bottom: edgeBottom,
            );
            setState(() {
              _popupOffset = next.$1;
              _popupSize = next.$2;
            });
          },
        ),
      ),
    );
  }

  Widget _surface(RemotePage page, {required bool interactive}) {
    final ffi = _ffiOf(page);
    if (ffi == null) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (!mounted) return;
        if (_ffiOf(page) != null) setState(() {});
      });
      return const ColoredBox(color: Colors.black);
    }
    return LayoutBuilder(builder: (context, constraints) {
      final view = Size(constraints.maxWidth, constraints.maxHeight);
      final picture = Stack(
        fit: StackFit.expand,
        children: [
          _picture(ffi),
          IgnorePointer(child: _cursor(ffi, view)),
        ],
      );
      if (!interactive) return picture;
      return Listener(
        onPointerHover: (e) => _sendMove(e.localPosition, view),
        onPointerMove: (e) => _sendMove(e.localPosition, view),
        onPointerDown: (e) => _sendButton(e, view, 'down'),
        onPointerUp: (e) => _sendButton(e, view, 'up'),
        child: picture,
      );
    });
  }

  Widget _picture(FFI ffi) {
    final display = _displayOf(ffi);
    final textureId = ffi.textureModel.getTextureId(display);
    return Obx(() {
      if (textureId.value < 0 || ffi.imageModel.useTextureRender != true) {
        return const ColoredBox(color: Colors.black);
      }
      final remote = _remoteSize(ffi);
      return SizedBox.expand(
        child: FittedBox(
          fit: BoxFit.fill,
          clipBehavior: Clip.hardEdge,
          child: SizedBox(
            width: remote.width,
            height: remote.height,
            child: Texture(
              textureId: textureId.value,
              filterQuality: FilterQuality.low,
            ),
          ),
        ),
      );
    });
  }

  Widget _cursor(FFI ffi, Size view) {
    return ListenableBuilder(
      listenable: ffi.cursorModel,
      builder: (context, _) {
        final model = ffi.cursorModel;
        final image = model.image ?? preDefaultCursor.image;
        if (image == null || view.width <= 0 || view.height <= 0) {
          return const SizedBox.shrink();
        }
        final remote = _remoteSize(ffi);
        final scaleX = view.width / remote.width;
        final scaleY = view.height / remote.height;
        final hotx = model.image == null ? image.width / 2.0 : model.hotx;
        final hoty = model.image == null ? image.height / 2.0 : model.hoty;
        final x = model.x - hotx;
        final y = scaleX == 0 ? 0.0 : (model.y - hoty) * scaleY / scaleX;
        return CustomPaint(
          painter: ImagePainter(image: image, x: x, y: y, scale: scaleX),
        );
      },
    );
  }

  KeyEventResult _onKey(FocusNode node, KeyEvent event) {
    if (event.logicalKey == LogicalKeyboardKey.escape && _popupIndex >= 0) {
      _closePopup();
      return KeyEventResult.handled;
    }
    if (!_syncActive) return KeyEventResult.ignored;
    final down = event is KeyDownEvent || event is KeyRepeatEvent;
    if (!down && event is! KeyUpEvent) return KeyEventResult.ignored;
    final lockModes = _lockModes();
    for (final ffi in _syncTargets()) {
      bind.sessionHandleFlutterKeyEvent(
        sessionId: ffi.sessionId,
        character: event.character ?? '',
        usbHid: event.physicalKey.usbHidUsage & 0xFFFF,
        lockModes: lockModes,
        downOrUp: down,
      );
    }
    return KeyEventResult.handled;
  }

  bool get _syncActive =>
      (screenWallSyncMode.value == 1 && _popupIndex >= 0) ||
      (screenWallSyncMode.value == 2 && _firstArmed);

  bool get _popupMouse => screenWallSyncMode.value == 1 && _popupIndex >= 0;

  void _closePopup() {
    setState(() {
      _popupIndex = -1;
      _popupOffset = null;
      _popupSize = null;
    });
    resetScreenWallMouseMode();
  }

  Map<String, String> _mouseMsg(Map<String, String> msg) {
    if (_popupMouse) {
      msg['screen_wall_popup'] = 'Y';
    }
    return msg;
  }

  void _sendMove(Offset local, Size view) {
    if (!_syncActive) return;
    for (final ffi in _syncTargets()) {
      final point = screenWallMapPoint(local, view, _remoteSize(ffi));
      bind.sessionSendMouse(
        sessionId: ffi.sessionId,
        msg: json.encode(_mouseMsg({
          'x': '${point.dx.toInt()}',
          'y': '${point.dy.toInt()}',
        })),
      );
    }
  }

  void _sendButton(PointerEvent event, Size view, String type) {
    if (!_syncActive) return;
    if (event.buttons == kMiddleMouseButton) return;
    if (type == 'down') {
      if (event.buttons == kSecondaryMouseButton) {
        _downButton = 'right';
      } else if (event.buttons == kPrimaryMouseButton) {
        _downButton = 'left';
      } else {
        return;
      }
    }
    _sendMove(event.localPosition, view);
    for (final ffi in _syncTargets()) {
      bind.sessionSendMouse(
        sessionId: ffi.sessionId,
        msg: json.encode(_mouseMsg({'type': type, 'buttons': _downButton})),
      );
    }
  }

  List<FFI> _syncTargets() {
    final out = <FFI>[];
    for (final tab in _tiles) {
      final page = tab.page;
      if (page is! RemotePage) continue;
      final ffi = _ffiOf(page);
      if (ffi == null || !ffi.ffiModel.keyboard) continue;
      out.add(ffi);
    }
    return out;
  }

  int _displayOf(FFI ffi) {
    return ffi.ffiModel.pi.currentDisplay == kAllDisplayValue
        ? 0
        : ffi.ffiModel.pi.currentDisplay;
  }

  Size _remoteSize(FFI ffi) {
    final display = _displayOf(ffi);
    final displays = ffi.ffiModel.pi.displays;
    if (display >= 0 && display < displays.length) {
      final item = displays[display];
      if (item.width > 0 && item.height > 0) {
        return Size(item.width.toDouble(), item.height.toDouble());
      }
    }
    return const Size(16, 9);
  }

  int _lockModes() {
    const capslock = 1;
    const numlock = 2;
    const scrolllock = 3;
    var lockModes = 0;
    if (HardwareKeyboard.instance.lockModesEnabled
        .contains(KeyboardLockMode.capsLock)) {
      lockModes |= (1 << capslock);
    }
    if (HardwareKeyboard.instance.lockModesEnabled
        .contains(KeyboardLockMode.numLock)) {
      lockModes |= (1 << numlock);
    }
    if (HardwareKeyboard.instance.lockModesEnabled
        .contains(KeyboardLockMode.scrollLock)) {
      lockModes |= (1 << scrolllock);
    }
    return lockModes;
  }

  FFI? _ffiOf(RemotePage page) {
    try {
      return page.ffi;
    } catch (_) {
      return null;
    }
  }
}
