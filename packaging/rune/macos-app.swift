// Finds, quits and lists the on-screen windows of one running app by process id.
// Usage: macos-app windows <pid> | quit <pid>
import AppKit

let args = CommandLine.arguments
guard args.count == 3, let pid = pid_t(args[2]) else {
  fputs("usage: macos-app windows|quit <pid>\n", stderr)
  exit(2)
}

switch args[1] {
case "windows":
  let options: CGWindowListOption = [.optionOnScreenOnly, .excludeDesktopElements]
  let all = CGWindowListCopyWindowInfo(options, kCGNullWindowID) as? [[String: Any]] ?? []
  for window in all
  where window[kCGWindowOwnerPID as String] as? pid_t == pid
    && window[kCGWindowLayer as String] as? Int == 0
  {
    let bounds = window[kCGWindowBounds as String] as? [String: Double] ?? [:]
    let id = window[kCGWindowNumber as String] as? Int ?? 0
    print("\(id) \(Int(bounds["Width"] ?? 0))x\(Int(bounds["Height"] ?? 0))")
  }
case "quit":
  guard let app = NSRunningApplication(processIdentifier: pid), app.terminate() else {
    fputs("the quit request was not delivered\n", stderr)
    exit(1)
  }
default:
  exit(2)
}
