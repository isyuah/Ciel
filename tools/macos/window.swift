// Resolve only Ciel's on-screen document window. Never capture unrelated desktop content.
import CoreGraphics
import Foundation

let pid = Int(CommandLine.arguments[1])!
let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []
for window in windows {
    guard window[kCGWindowOwnerPID as String] as? Int == pid,
          window[kCGWindowLayer as String] as? Int == 0,
          let bounds = window[kCGWindowBounds as String] as? [String: NSNumber],
          let width = bounds["Width"], width.doubleValue >= 800,
          let id = window[kCGWindowNumber as String] as? Int else { continue }
    print(id)
    exit(0)
}
exit(1)
