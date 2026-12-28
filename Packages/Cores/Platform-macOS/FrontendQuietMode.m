// Quiet mode for the render and loopback fixtures. Production builds compile nothing here.
//
// The fixture must not take focus from the person at this Mac. These overrides are installed
// before `main`, so they cover GPUI, AppKit and the app without a change at any call site.
// Set GHO_FRONTEND_FIXTURE_FOCUS=1 for normal activation, key windows and menus.
#if FRONTEND_RENDER_FIXTURE
#import <AppKit/AppKit.h>
#import <QuartzCore/QuartzCore.h>
#import <objc/runtime.h>

static __weak NSWindow *quietKey;
static id<NSObject> quietActivity;
static void (*orderWindow)(id, SEL, NSWindowOrderingMode, NSInteger);
static void (*orderOut)(id, SEL, id);
static void (*setLevel)(id, SEL, NSInteger);
static NSPasteboard *(*namedPasteboard)(id, SEL, NSString *);

// AppKit raises the parent of an alert through private calls. One level below normal windows, a
// raised window still stays behind every other app.
static const NSInteger quietLevel = NSNormalWindowLevel - 1;

static IMP replace(Class type, SEL selector, id block) {
    return method_setImplementation(class_getInstanceMethod(type, selector), imp_implementationWithBlock(block));
}

static BOOL isStatusItem(NSWindow *window) {
    return [NSStringFromClass(window.class) hasPrefix:@"NSStatusBar"];
}

// Behind every other window. A visible window keeps its place.
static void orderBack(NSWindow *window) {
    if (isStatusItem(window)) {
        orderWindow(window, @selector(orderWindow:relativeTo:), NSWindowAbove, 0);
        return;
    }
    // A click by the person passes through. Fixture clicks are posted inside the app.
    window.ignoresMouseEvents = YES;
    window.level = quietLevel;
    if (!window.isVisible) orderWindow(window, @selector(orderWindow:relativeTo:), NSWindowBelow, 0);
}

// The app sees a key window, so focus rings, shortcuts and posted keys work. The window server
// never does. This also keeps typing away from nonactivating panels.
static void setQuietKey(NSWindow *window) {
    NSWindow *previous = quietKey;
    if (previous == window || (window && !window.canBecomeKeyWindow)) return;
    quietKey = window;
    [previous resignKeyWindow];
    [window becomeKeyWindow];
}

static void releaseQuietKey(NSWindow *window) {
    if (quietKey != window) return;
    NSWindow *next = window.sheetParent;
    for (NSWindow *other in NSApp.orderedWindows) {
        if (next) break;
        if (other != window && other.isVisible && other.canBecomeKeyWindow) next = other;
    }
    setQuietKey(next);
}

static void quietApplication(void) {
    Class app = NSApplication.class;
    replace(app, @selector(activateIgnoringOtherApps:), ^(id host, BOOL force) {});
    replace(app, @selector(activate), ^(id host) {});
    replace(NSRunningApplication.class, @selector(activateWithOptions:),
        ^BOOL(id host, NSApplicationActivationOptions options) { return NO; });
    replace(app, @selector(requestUserAttention:), ^NSInteger(id host, NSRequestUserAttentionType type) { return 0; });
    replace(app, @selector(keyWindow), ^NSWindow *(id host) { return quietKey; });
    __block BOOL (*setPolicy)(id, SEL, NSApplicationActivationPolicy);
    setPolicy = (void *)replace(app, @selector(setActivationPolicy:), ^BOOL(id host, NSApplicationActivationPolicy policy) {
        return policy == NSApplicationActivationPolicyRegular
            || setPolicy(host, @selector(setActivationPolicy:), policy);
    });
    // Fires for clicks in other apps, which would close the dashboard during a run.
    replace(object_getClass(NSEvent.class), @selector(addGlobalMonitorForEventsMatchingMask:handler:),
        ^id(id host, NSEventMask mask, id handler) { return nil; });
}

static void quietWindows(void) {
    Class window = NSWindow.class;
    orderWindow = (void *)replace(window, @selector(orderWindow:relativeTo:),
        ^(NSWindow *host, NSWindowOrderingMode mode, NSInteger other) {
            if (mode == NSWindowAbove && other == 0) orderBack(host);
            else orderWindow(host, @selector(orderWindow:relativeTo:), mode, other);
        });
    setLevel = (void *)replace(window, @selector(setLevel:), ^(NSWindow *host, NSInteger level) {
        setLevel(host, @selector(setLevel:), isStatusItem(host) ? level : quietLevel);
    });
    orderOut = (void *)replace(window, @selector(orderOut:), ^(NSWindow *host, id sender) {
        orderOut(host, @selector(orderOut:), sender);
        releaseQuietKey(host);
    });
    replace(window, @selector(orderFront:), ^(NSWindow *host, id sender) { orderBack(host); });
    replace(window, @selector(orderFrontRegardless), ^(NSWindow *host) { orderBack(host); });
    replace(window, @selector(makeKeyAndOrderFront:), ^(NSWindow *host, id sender) {
        orderBack(host);
        setQuietKey(host);
    });
    replace(window, @selector(makeKeyWindow), ^(NSWindow *host) { setQuietKey(host); });
    replace(window, @selector(isKeyWindow), ^BOOL(NSWindow *host) { return quietKey == host; });
    // GPUI and WebKit stop drawing when a window is covered, so report open windows as visible.
    replace(window, @selector(occlusionState), ^NSWindowOcclusionState(NSWindow *host) {
        return host.isVisible ? NSWindowOcclusionStateVisible : 0;
    });
    // A view's display link pauses while its window is covered. The screen's link does not.
    replace(NSView.class, @selector(displayLinkWithTarget:selector:),
        ^CADisplayLink *(NSView *host, id target, SEL selector) {
            NSScreen *screen = host.window.screen ?: NSScreen.screens.firstObject;
            return [screen displayLinkWithTarget:target selector:selector];
        });
    // Lets a capture show the pixels of a display with another scale.
    const char *scale = getenv("GHO_FRONTEND_FIXTURE_SCALE");
    if (scale) {
        const CGFloat factor = atof(scale);
        replace(window, @selector(backingScaleFactor), ^CGFloat(NSWindow *host) { return factor; });
        replace(NSScreen.class, @selector(backingScaleFactor), ^CGFloat(NSScreen *host) { return factor; });
    }
    NSNotificationCenter *center = NSNotificationCenter.defaultCenter;
    [center addObserverForName:NSWindowWillCloseNotification object:nil queue:nil
        usingBlock:^(NSNotification *note) { releaseQuietKey(note.object); }];
    [center addObserverForName:NSWindowDidEndSheetNotification object:nil queue:nil
        usingBlock:^(NSNotification *note) { setQuietKey(note.object); }];
}

static void quietMenusAndPasteboard(void) {
    // An open menu takes the keyboard and pointer, so it is recorded and not shown.
    replace(NSMenu.class, @selector(popUpMenuPositioningItem:atLocation:inView:),
        ^BOOL(NSMenu *menu, NSMenuItem *item, NSPoint location, NSView *view) {
            NSString *titles = [[menu.itemArray valueForKey:@"title"] componentsJoinedByString:@", "];
            fprintf(stderr, "quiet menu not shown: %s\n", titles.UTF8String);
            return NO;
        });
    Class pasteboard = object_getClass(NSPasteboard.class);
    namedPasteboard = (void *)replace(pasteboard, @selector(pasteboardWithName:), ^NSPasteboard *(id host, NSString *name) {
        return namedPasteboard(host, @selector(pasteboardWithName:),
            [name isEqualToString:NSPasteboardNameGeneral] ? @"GHOrchestratorFixture" : name);
    });
    replace(pasteboard, @selector(generalPasteboard),
        ^NSPasteboard *(id host) { return [NSPasteboard pasteboardWithName:NSPasteboardNameGeneral]; });
}

__attribute__((constructor)) static void installQuietMode(void) {
    const char *focus = getenv("GHO_FRONTEND_FIXTURE_FOCUS");
    if (focus && strcmp(focus, "1") == 0) return;
    @autoreleasepool {
        quietApplication();
        quietWindows();
        quietMenusAndPasteboard();
        // A covered background app is otherwise subject to App Nap.
        quietActivity = [NSProcessInfo.processInfo
            beginActivityWithOptions:NSActivityUserInitiatedAllowingIdleSystemSleep reason:@"Quiet fixture"];
        fprintf(stderr, "quiet mode on\n");
    }
}
#endif
