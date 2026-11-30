// 由 HomeDrop 呼叫：osascript -l JavaScript airdrop.js <檔案...>
// 開啟 macOS 原生 AirDrop 視窗，等使用者送出或關閉後結束。
ObjC.import('AppKit');
function visible(app) {
  var n = 0, ws = app.windows;
  for (var j = 0; j < ws.count; j++) if (ws.objectAtIndex(j).isVisible) n++;
  return n;
}
function run(argv) {
  var app = $.NSApplication.sharedApplication;
  app.setActivationPolicy($.NSApplicationActivationPolicyAccessory);
  var svc = $.NSSharingService.sharingServiceNamed($.NSSharingServiceNameSendViaAirDrop);
  if (!svc || svc.isNil()) return "NO_SERVICE";
  var items = $.NSMutableArray.alloc.init;
  argv.forEach(function (p) { items.addObject($.NSURL.fileURLWithPath(p)); });
  if (!svc.canPerformWithItems(items)) return "CANNOT";
  app.activateIgnoringOtherApps(true);
  svc.performWithItems(items);
  var seen = false;
  for (var i = 0; i < 1200; i++) { // 最多 10 分鐘
    $.NSRunLoop.currentRunLoop.runUntilDate($.NSDate.dateWithTimeIntervalSinceNow(0.5));
    var n = visible(app);
    if (n > 0) seen = true;
    else if (seen) break;
    else if (i > 20) break; // 10 秒內沒出現視窗就放棄
  }
  return "OK";
}
