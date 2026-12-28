// Runs a fixture command and fails if the fixture app takes focus or moves the pointer.
//
//   swift Tests/RustFrontendLoopback/quiet_check.swift <GHOrchestrator.app> <command> [arguments]
//
// It samples every 50 ms. On the first failure it stops the app and the command.
import AppKit

let arguments = CommandLine.arguments
guard arguments.count >= 3 else { fatalError("usage: quiet_check.swift <app> <command> [arguments]") }
let executable = URL(filePath: arguments[1]).appending(path: "Contents/MacOS/GHOrchestrator").resolvingSymlinksInPath().path

func fixtureApps() -> [NSRunningApplication] {
    NSWorkspace.shared.runningApplications.filter { $0.executableURL?.resolvingSymlinksInPath().path == executable }
}

func describe(_ moment: String) {
    let front = NSWorkspace.shared.frontmostApplication
    let pointer = NSEvent.mouseLocation
    print("\(moment): frontmost=\(front?.localizedName ?? "none") pid=\(front?.processIdentifier ?? 0)"
        + " pointer=\(Int(pointer.x)),\(Int(pointer.y)) clipboard=\(NSPasteboard.general.changeCount)")
}

/// Seconds since the mouse or trackpad last moved the pointer. Moves made by software do not count.
func sinceHardwareMove() -> Double {
    [CGEventType.mouseMoved, .leftMouseDragged, .rightMouseDragged, .otherMouseDragged]
        .map { CGEventSource.secondsSinceLastEventType(.hidSystemState, eventType: $0) }.min() ?? 0
}

/// The process that receives typing. This needs the Accessibility permission.
func keyboardOwner() -> pid_t? {
    var value: CFTypeRef?
    guard AXIsProcessTrusted(), AXUIElementCopyAttributeValue(
        AXUIElementCreateSystemWide(), kAXFocusedApplicationAttribute as CFString, &value
    ) == .success, let value else { return nil }
    var pid: pid_t = 0
    AXUIElementGetPid(value as! AXUIElement, &pid)
    return pid
}

guard fixtureApps().isEmpty else { fatalError("This fixture app is already running.") }
var failure: String?
var samples = 0, seen = 0, keyboardSamples = 0, windowSamples = 0, covered = 0
var frontPID = NSWorkspace.shared.frontmostApplication?.processIdentifier ?? 0, frontSince = Date.distantPast
var pointer = NSEvent.mouseLocation
var unexplainedMove: TimeInterval?

/// The system reports a hardware move up to a second late, so wait before blaming the fixture.
func samplePointer() {
    let now = ProcessInfo.processInfo.systemUptime
    let location = NSEvent.mouseLocation
    if location != pointer { unexplainedMove = unexplainedMove ?? now }
    pointer = location
    guard let moved = unexplainedMove else { return }
    if sinceHardwareMove() < now - moved + 1.5 {
        unexplainedMove = nil
    } else if now - moved > 2 {
        failure = "the pointer moved without the mouse"
    }
}

func sample() {
    samples += 1
    samplePointer()
    let apps = fixtureApps()
    guard !apps.isEmpty else { return }
    seen += 1
    let pids = Set(apps.map(\.processIdentifier))
    let front = NSWorkspace.shared.frontmostApplication?.processIdentifier ?? 0
    if pids.contains(front) { failure = "the fixture became frontmost" }
    if front != frontPID { (frontPID, frontSince) = (front, Date()) }
    if apps.contains(where: { $0.activationPolicy == .regular }) { failure = "the fixture has a Dock icon" }
    if let owner = keyboardOwner() {
        keyboardSamples += 1
        if pids.contains(owner) { failure = "the fixture receives the keyboard" }
    }

    // Front to back, without menu bar items. No fixture window may cover the app in use. Other apps are not compared,
    // because Stage Manager reorders them when the person changes apps.
    let windows = (CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID)
        as? [[String: Any]] ?? []).compactMap { window -> (owner: pid_t, frame: CGRect)? in
        guard let owner = window[kCGWindowOwnerPID as String] as? pid_t,
              window[kCGWindowLayer as String] as? Int != Int(CGWindowLevelForKey(.statusWindow)),
              let bounds = window[kCGWindowBounds as String] as? NSDictionary,
              let frame = CGRect(dictionaryRepresentation: bounds) else { return nil }
        return (owner, frame)
    }
    for (index, window) in windows.enumerated() where pids.contains(window.owner) {
        windowSamples += 1
        if frontSince.timeIntervalSinceNow < -1,
           let below = windows[index...].first(where: { $0.owner == front && $0.frame.intersects(window.frame) }) {
            failure = "a fixture window at \(window.frame) covers the app in use at \(below.frame)"
        }
        if windows[..<index].contains(where: { !pids.contains($0.owner) && $0.frame.contains(window.frame) }) { covered += 1 }
    }
}

describe("before")
let child = Process()
child.executableURL = URL(filePath: "/usr/bin/env")
child.arguments = Array(arguments[2...])
try child.run()
var middle = false
while child.isRunning, failure == nil {
    RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.05))
    sample()
    if !middle, windowSamples > 5 { middle = true; describe("during") }
}
if failure != nil {
    fixtureApps().forEach { $0.forceTerminate() }
    child.terminate()
}
child.waitUntilExit()
while unexplainedMove != nil, failure == nil {
    RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.05))
    samplePointer()
}
describe("after")
print("samples=\(samples) app=\(seen) windows=\(windowSamples) covered=\(covered) keyboard=\(keyboardSamples)")
if let failure { print("FAIL: \(failure)"); exit(1) }
guard windowSamples > 0 else { print("FAIL: no fixture window was seen"); exit(1) }
guard child.terminationStatus == 0 else { print("FAIL: the command exited with \(child.terminationStatus)"); exit(1) }
print("PASS: the fixture did not take focus or move the pointer")
