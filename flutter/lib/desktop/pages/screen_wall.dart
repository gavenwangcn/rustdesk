import 'dart:ui';

import 'package:flutter_hbb/models/platform_model.dart';
import 'package:get/get.dart';

const kScreenWallTabKey = '__screen_wall__';
const kScreenWallSyncOptionKey = 'screen-wall-input-sync';
const kScreenWallMouseOptionKey = 'screen-wall-mouse-mode';

final RxInt screenWallSyncMode = 1.obs;
final RxInt screenWallMouseMode = 1.obs;

int screenWallCellCount(int mode) {
  if (mode == 16) return 16;
  if (mode == 6) return 6;
  return 12;
}

int screenWallColumns(int mode) => mode == 6 ? 3 : 4;

int screenWallSlotModeOf(String stored) {
  if (stored == '16') return 16;
  if (stored == '6') return 6;
  return 12;
}

int screenWallSyncModeOf(String stored) => stored == '2' ? 2 : 1;

int screenWallMouseModeOf(String stored) {
  if (stored == '2') return 2;
  if (stored == '3') return 3;
  return 1;
}

var _screenWallSyncLoaded = false;

void ensureScreenWallSyncMode() {
  if (_screenWallSyncLoaded) return;
  _screenWallSyncLoaded = true;
  screenWallSyncMode.value = screenWallSyncModeOf(
      bind.mainGetLocalOption(key: kScreenWallSyncOptionKey));
}

void setScreenWallSyncMode(int mode) {
  final next = mode == 2 ? 2 : 1;
  bind.mainSetLocalOption(key: kScreenWallSyncOptionKey, value: '$next');
  screenWallSyncMode.value = next;
  if (next != 1) resetScreenWallMouseMode();
}

var _screenWallMouseLoaded = false;

void ensureScreenWallMouseMode() {
  if (_screenWallMouseLoaded) return;
  _screenWallMouseLoaded = true;
  screenWallMouseMode.value = screenWallMouseModeOf(
      bind.mainGetLocalOption(key: kScreenWallMouseOptionKey));
}

void setScreenWallMouseMode(int mode) {
  final next = screenWallMouseModeOf('$mode');
  bind.mainSetLocalOption(key: kScreenWallMouseOptionKey, value: '$next');
  screenWallMouseMode.value = next;
}

void resetScreenWallMouseMode() {
  setScreenWallMouseMode(1);
}

bool screenWallYoloApplies({required bool popupOpen, required int mouseMode}) {
  return popupOpen && (mouseMode == 2 || mouseMode == 3);
}

bool screenWallSingleYoloSuppressNative(
    {required bool popupOpen, required int mouseMode}) {
  return popupOpen && mouseMode == 3;
}

Offset screenWallClampPopup(Offset pos, Size page, Size popup) {
  final maxX = page.width > popup.width ? page.width - popup.width : 0.0;
  final maxY = page.height > popup.height ? page.height - popup.height : 0.0;
  return Offset(pos.dx.clamp(0.0, maxX), pos.dy.clamp(0.0, maxY));
}

(Offset, Size) screenWallResizePopup({
  required Offset pos,
  required Size size,
  required Size page,
  required Offset delta,
  bool left = false,
  bool right = false,
  bool top = false,
  bool bottom = false,
}) {
  const minWidth = 240.0;
  const minHeight = 160.0;
  var x = pos.dx;
  var y = pos.dy;
  var w = size.width;
  var h = size.height;
  double clampSize(double value, double min, double max) {
    if (max <= 0) return 0;
    if (max < min) return max;
    return value.clamp(min, max).toDouble();
  }
  if (right) {
    w = clampSize(w + delta.dx, minWidth, page.width - x);
  }
  if (bottom) {
    h = clampSize(h + delta.dy, minHeight, page.height - y);
  }
  if (left) {
    final nextW = clampSize(w - delta.dx, minWidth, x + w);
    x = x + w - nextW;
    w = nextW;
  }
  if (top) {
    final nextH = clampSize(h - delta.dy, minHeight, y + h);
    y = y + h - nextH;
    h = nextH;
  }
  w = clampSize(w, minWidth, page.width);
  h = clampSize(h, minHeight, page.height);
  final clamped = screenWallClampPopup(Offset(x, y), page, Size(w, h));
  return (clamped, Size(w, h));
}

Offset screenWallMapPoint(Offset local, Size view, Size remote) {
  if (view.width <= 0 ||
      view.height <= 0 ||
      remote.width <= 0 ||
      remote.height <= 0) {
    return Offset.zero;
  }
  final x = (local.dx / view.width * remote.width).clamp(0.0, remote.width - 1);
  final y =
      (local.dy / view.height * remote.height).clamp(0.0, remote.height - 1);
  return Offset(x.toDouble(), y.toDouble());
}

/// 按标签原顺序取出远端页，丢掉屏幕墙自己，再截到当前格数。
List<T> screenWallTiles<T>(
    Iterable<T> tabs, bool Function(T) isRemote, int mode) {
  final n = screenWallCellCount(mode);
  return tabs.where(isRemote).take(n).toList();
}
