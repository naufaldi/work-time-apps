#import <AppKit/AppKit.h>
#import <CoreGraphics/CoreGraphics.h>

int foreground(unsigned char *name, unsigned capacity, unsigned *idle) {
    @autoreleasepool {
        NSDictionary *session = [(NSDictionary *)CGSessionCopyCurrentDictionary() autorelease];
        if (!session) return -1;
        if ([session[@"CGSSessionScreenIsLocked"] boolValue] ||
            ![session[(NSString *)kCGSessionOnConsoleKey] boolValue]) return 1;
        double seconds = CGEventSourceSecondsSinceLastEventType(
            kCGEventSourceStateCombinedSessionState, kCGAnyInputEventType);
        if (!isfinite(seconds) || seconds < 0) return -1;
        *idle = (unsigned)(MIN(seconds, 86400) * 1000);
        NSRunningApplication *app = NSWorkspace.sharedWorkspace.frontmostApplication;
        if ([app.bundleIdentifier isEqualToString:@"com.apple.loginwindow"]) return 1;
        return [app.localizedName getCString:(char *)name maxLength:capacity
                                  encoding:NSUTF8StringEncoding] ? 0 : 2;
    }
}
