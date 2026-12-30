import 'dart:ui';

import 'package:flutter_hbb/desktop/pages/screen_wall.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  test('screen wall cell count is 6, 12 or 16', () {
    expect(screenWallCellCount(6), 6);
    expect(screenWallCellCount(12), 12);
    expect(screenWallCellCount(16), 16);
    expect(screenWallCellCount(8), 12);
    expect(screenWallCellCount(0), 12);
    expect(screenWallCellCount(1), 12);
    expect(screenWallCellCount(15), 12);
    expect(screenWallCellCount(32), 12);
    expect(screenWallColumns(6), 3);
    expect(screenWallColumns(12), 4);
    expect(screenWallColumns(16), 4);
    expect(screenWallSlotModeOf('6'), 6);
    expect(screenWallSlotModeOf('16'), 16);
    expect(screenWallSlotModeOf('12'), 12);
    expect(screenWallSlotModeOf('8'), 12);
  });

  test('screen wall tiles drop the screen wall tab and keep remote order', () {
    final tabs = [
      _Tab(kScreenWallTabKey, false),
      _Tab('a', true),
      _Tab('b', true),
      _Tab(kScreenWallTabKey, false),
      _Tab('c', true),
    ];

    final tiles = screenWallTiles(tabs, (tab) => tab.remote, 12);

    expect(tiles.map((tab) => tab.key).toList(), ['a', 'b', 'c']);
    expect(kScreenWallTabKey, '__screen_wall__');
  });

  test('12-cell mode keeps the first 12 of 13 remotes', () {
    final tabs = [for (var i = 0; i < 13; i++) _Tab('$i', true)];

    final tiles = screenWallTiles(tabs, (tab) => tab.remote, 12);

    expect(tiles.map((tab) => tab.key).toList(),
        [for (var i = 0; i < 12; i++) '$i']);
  });

  test('6-cell mode keeps the first 6 of 7 remotes', () {
    final tabs = [for (var i = 0; i < 7; i++) _Tab('$i', true)];

    final tiles = screenWallTiles(tabs, (tab) => tab.remote, 6);

    expect(tiles.map((tab) => tab.key).toList(),
        [for (var i = 0; i < 6; i++) '$i']);
  });

  test('16-cell mode keeps 3 remotes when fewer than 16 are connected', () {
    final tabs = [
      _Tab(kScreenWallTabKey, false),
      _Tab('a', true),
      _Tab('b', true),
      _Tab('c', true),
    ];

    final tiles = screenWallTiles(tabs, (tab) => tab.remote, 16);

    expect(tiles.map((tab) => tab.key).toList(), ['a', 'b', 'c']);
  });

  test('screen wall sync mode is 2 only when stored as 2', () {
    expect(screenWallSyncModeOf('1'), 1);
    expect(screenWallSyncModeOf('2'), 2);
    expect(screenWallSyncModeOf(''), 1);
    expect(screenWallSyncModeOf('8'), 1);
  });

  test('screen wall mouse mode is 2 or 3 only when stored as 2 or 3', () {
    expect(screenWallMouseModeOf('1'), 1);
    expect(screenWallMouseModeOf('2'), 2);
    expect(screenWallMouseModeOf('3'), 3);
    expect(screenWallMouseModeOf(''), 1);
    expect(screenWallMouseModeOf('8'), 1);
  });

  test('YOLO mouse mode applies only while the screen wall popup is open', () {
    expect(screenWallYoloApplies(popupOpen: true, mouseMode: 2), isTrue);
    expect(screenWallYoloApplies(popupOpen: true, mouseMode: 3), isTrue);
    expect(screenWallYoloApplies(popupOpen: false, mouseMode: 2), isFalse);
    expect(screenWallYoloApplies(popupOpen: false, mouseMode: 3), isFalse);
    expect(screenWallYoloApplies(popupOpen: true, mouseMode: 1), isFalse);
  });

  test('single YOLO suppresses native mouse move and click only in the popup',
      () {
    expect(
        screenWallSingleYoloSuppressNative(popupOpen: true, mouseMode: 3),
        isTrue);
    expect(
        screenWallSingleYoloSuppressNative(popupOpen: true, mouseMode: 2),
        isFalse);
    expect(
        screenWallSingleYoloSuppressNative(popupOpen: false, mouseMode: 3),
        isFalse);
  });

  test('screen wall maps a point by each remote size', () {
    final mapped = screenWallMapPoint(
      const Offset(50, 25),
      const Size(100, 50),
      const Size(200, 100),
    );
    expect(mapped.dx, 100);
    expect(mapped.dy, 50);
  });

  test('screen wall popup stays inside the page', () {
    final clamped = screenWallClampPopup(
      const Offset(-20, 900),
      const Size(800, 600),
      const Size(400, 300),
    );
    expect(clamped.dx, 0);
    expect(clamped.dy, 300);
  });

  test('screen wall popup grows when the right edge is dragged', () {
    final resized = screenWallResizePopup(
      pos: const Offset(100, 80),
      size: const Size(400, 300),
      page: const Size(800, 600),
      delta: const Offset(40, 0),
      right: true,
    );
    expect(resized.$1.dx, 100);
    expect(resized.$2.width, 440);
    expect(resized.$2.height, 300);
  });
}

class _Tab {
  _Tab(this.key, this.remote);

  final String key;
  final bool remote;
}
