// Reads and drives one running app by process id, the way a person's pointer would.
// Usage: macos-app windows <pid> | quit <pid> | header <pid> <width> <height>
import AppKit
import ApplicationServices

func fail(_ message: String) -> Never {
  fputs("\(message)\n", stderr)
  exit(1)
}

let args = CommandLine.arguments
guard args.count >= 3, let pid = pid_t(args[2]) else { fail("usage: windows|quit|header <pid>") }

func attribute(_ element: AXUIElement, _ name: String) -> CFTypeRef? {
  var value: CFTypeRef?
  return AXUIElementCopyAttributeValue(element, name as CFString, &value) == .success ? value : nil
}

func element(_ parent: AXUIElement, _ name: String) -> AXUIElement? {
  guard let value = attribute(parent, name), CFGetTypeID(value) == AXUIElementGetTypeID() else {
    return nil
  }
  return (value as! AXUIElement)
}

func frame(_ element: AXUIElement) -> CGRect? {
  guard let position = attribute(element, kAXPositionAttribute),
    let extent = attribute(element, kAXSizeAttribute)
  else { return nil }
  var origin = CGPoint.zero
  var size = CGSize.zero
  AXValueGetValue(position as! AXValue, .cgPoint, &origin)
  AXValueGetValue(extent as! AXValue, .cgSize, &size)
  return CGRect(origin: origin, size: size)
}

func descendants(_ root: AXUIElement) -> [AXUIElement] {
  let children = attribute(root, kAXChildrenAttribute) as? [AXUIElement] ?? []
  return children + children.flatMap(descendants)
}

func tab(_ window: AXUIElement, _ name: String) -> AXUIElement? {
  descendants(window).first { item in
    guard attribute(item, kAXRoleAttribute) as? String == kAXRadioButtonRole else { return false }
    let names = [kAXTitleAttribute, kAXDescriptionAttribute].compactMap {
      attribute(item, $0) as? String
    }
    return names.contains(name)
  }
}

func wait(_ what: String, _ ready: () -> Bool) {
  for _ in 0..<50 {
    if ready() { return }
    usleep(200_000)
  }
  fail(what)
}

func click(_ rect: CGRect) {
  let point = CGPoint(x: rect.midX, y: rect.midY)
  for type in [CGEventType.mouseMoved, .leftMouseDown, .leftMouseUp] {
    CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: point, mouseButton: .left)?
      .post(tap: .cghidEventTap)
    usleep(100_000)
  }
}

func checkHeader(width: Double, height: Double) {
  guard AXIsProcessTrusted() else { fail("this session may not drive other apps") }
  let app = AXUIElementCreateApplication(pid)
  NSRunningApplication(processIdentifier: pid)?.activate()
  var found: AXUIElement?
  wait("no window to drive") {
    found = (attribute(app, kAXWindowsAttribute) as? [AXUIElement])?.first
    return found != nil
  }
  let window = found!
  var origin = CGPoint(x: 0, y: 30)
  var size = CGSize(width: width, height: height)
  AXUIElementSetAttributeValue(
    window, kAXPositionAttribute as CFString, AXValueCreate(.cgPoint, &origin)!)
  AXUIElementSetAttributeValue(window, kAXSizeAttribute as CFString, AXValueCreate(.cgSize, &size)!)
  wait("the window did not become \(Int(width)) wide") { frame(window).map { Double($0.width) } == width }
  wait("no Today tab") { tab(window, "Today") != nil }
  sleep(1)

  let controls = [kAXCloseButtonAttribute, kAXMinimizeButtonAttribute, kAXZoomButtonAttribute]
  for name in controls {
    guard let button = element(window, name), let place = frame(button) else { fail("no \(name)") }
    for item in descendants(window) {
      let role = attribute(item, kAXRoleAttribute) as? String
      let native = attribute(item, kAXSubroleAttribute) as? String
      guard [kAXRadioButtonRole, kAXButtonRole].contains(role ?? ""),
        !["AXCloseButton", "AXMinimizeButton", "AXZoomButton", "AXFullScreenButton"]
          .contains(native ?? ""),
        let other = frame(item), !other.isEmpty
      else { continue }
      if other.intersects(place) {
        let label = attribute(item, kAXTitleAttribute) ?? attribute(item, kAXDescriptionAttribute)
        fail("\(name) \(place) covers \(label ?? "a control" as CFString) \(other)")
      }
    }
  }

  for name in ["History", "Today"] {
    guard let item = tab(window, name), let place = frame(item) else { fail("no \(name) tab") }
    click(place)
    wait("clicking \(name) did not open it") {
      tab(window, name).flatMap { attribute($0, kAXValueAttribute) as? Int } == 1
    }
  }
  click(frame(element(window, kAXMinimizeButtonAttribute)!)!)
  wait("the minimize button did not work") {
    attribute(window, kAXMinimizedAttribute) as? Bool == true
  }
  AXUIElementSetAttributeValue(window, kAXMinimizedAttribute as CFString, kCFBooleanFalse)
  wait("the window did not come back") {
    attribute(window, kAXMinimizedAttribute) as? Bool == false
  }
  sleep(1)
  let today = frame(tab(window, "Today")!)!
  let zoom = frame(element(window, kAXZoomButtonAttribute)!)!
  print("\(Int(width))x\(Int(height)): window buttons end at \(zoom.maxX), Today starts at \(today.minX)")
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
    fail("the quit request was not delivered")
  }
case "header":
  guard args.count == 5, let width = Double(args[3]), let height = Double(args[4]) else {
    fail("usage: header <pid> <width> <height>")
  }
  checkHeader(width: width, height: height)
default:
  fail("unknown command \(args[1])")
}
