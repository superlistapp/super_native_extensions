import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:irondash_message_channel/irondash_message_channel.dart';
import 'package:super_native_extensions/src/data_provider.dart';
import 'package:super_native_extensions/src/native/clipboard_writer.dart';
import 'package:super_native_extensions/src/native/context.dart';

void main() {
  final context = MockMessageChannelContext();
  setContextOverride(context);
  final writer = ClipboardWriterImpl();
  const channel = 'ClipboardWriter';

  context.registerMockMethodCallHandler('DataProviderManager', (call) async {
    expect(call.method, 'unregisterDataProvider');
    return null;
  });

  test('handles early and deferred releases from one write', () async {
    final disposed = <int>[];
    final handles = [
      for (final id in [1, 2])
        DataProviderHandle(id, DataProvider(representations: []))
          ..onDispose.addListener(() => disposed.add(id)),
    ];
    context.registerMockMethodCallHandler(channel, (call) async {
      expect(call.method, 'writeToClipboard');
      await context.invokeMethod(channel, 'releaseDataProvider', 1);
      return null;
    });
    await writer.write(handles);
    expect(disposed, [1]);
    await context.invokeMethod(channel, 'releaseDataProvider', 2);
    expect(disposed, [1, 2]);
  });

  test('a failed write leaves cleanup to the caller', () async {
    final handle = DataProviderHandle(3, DataProvider(representations: []));
    var disposed = false;
    handle.onDispose.addListener(() => disposed = true);
    context.registerMockMethodCallHandler(channel, (call) async {
      throw PlatformException(code: 'write_failed');
    });
    await expectLater(
      writer.write([handle]),
      throwsA(isA<PlatformException>()),
    );
    await context.invokeMethod(channel, 'releaseDataProvider', 3);
    expect(disposed, isFalse);
    await handle.dispose();
    expect(disposed, isTrue);
  });
}
