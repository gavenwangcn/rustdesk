import 'package:flutter/widgets.dart';
import 'package:flutter_hbb/desktop/widgets/tabbar_widget.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  test('inserting the screen wall keeps remote pages in tab order', () {
    const remote = SizedBox();
    const wall = SizedBox();
    expect(tabPageWidgetsMatch([remote], [wall, remote]), isFalse);
    expect(tabPageWidgetsMatch([wall, remote], [wall, remote]), isTrue);
  });
}
