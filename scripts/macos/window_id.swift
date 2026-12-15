// window_id <pid>: prints the id of the largest window <pid> has on screen, for `screencapture -l`,
// then how many windows it has on screen and the rectangle around them all as x,y,w,h in points,
// for `screencapture -R` when a sheet (a window of its own) is attached.
import CoreGraphics
import Foundation

guard CommandLine.arguments.count == 2, let pid = pid_t(CommandLine.arguments[1]) else {
    FileHandle.standardError.write(Data("usage: window_id <pid>\n".utf8))
    exit(2)
}

let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID)
    as? [[String: Any]] ?? []
let owned = windows
    .filter { ($0[kCGWindowOwnerPID as String] as? pid_t) == pid && ($0[kCGWindowLayer as String] as? Int) == 0 }
    .compactMap { window -> (id: CGWindowID, rect: CGRect)? in
        guard let id = window[kCGWindowNumber as String] as? CGWindowID,
              let bounds = window[kCGWindowBounds as String] as? NSDictionary,
              let rect = CGRect(dictionaryRepresentation: bounds as CFDictionary) else { return nil }
        return (id, rect)
    }

guard let best = owned.max(by: { $0.rect.width * $0.rect.height < $1.rect.width * $1.rect.height })
else { exit(1) }
let around = owned.dropFirst().reduce(owned[0].rect) { $0.union($1.rect) }
print("\(best.id) \(owned.count) \(Int(around.minX)),\(Int(around.minY)),\(Int(around.width)),\(Int(around.height))")
