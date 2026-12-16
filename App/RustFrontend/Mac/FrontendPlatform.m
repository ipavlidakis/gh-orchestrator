#import "FrontendPlatform.h"
#import <AppKit/AppKit.h>

enum { StatusClick = 1, OpenSettings, DismissDashboard, AppearanceChanged, WindowVisibility };

@interface GHOFrontendPlatform : NSObject
@property NSStatusItem *statusItem;
@property (weak) NSWindow *dashboard;
@property (weak) NSRunningApplication *previousApp;
@property (weak) NSWindow *previousWindow;
@property (weak) NSWindow *settings;
@property id localMonitor;
@property id globalMonitor;
@property NSArray *settingsObservers;
@property id appearanceObserver;
@property (nonatomic) void (*event)(int32_t);
@end

static void *settingsVisibilityContext = &settingsVisibilityContext;

@implementation GHOFrontendPlatform

- (void)send:(int32_t)event {
    // Native notifications can occur while GPUI is updating a window.
    dispatch_async(dispatch_get_main_queue(), ^{ self.event(event); });
}

- (void)statusClicked:(id)sender {
    [self send:StatusClick];
}

- (void)start {
    self.statusItem = [NSStatusBar.systemStatusBar statusItemWithLength:NSVariableStatusItemLength];
    NSStatusBarButton *button = self.statusItem.button;
    NSImage *icon = [NSBundle.mainBundle imageForResource:@"MenuBarIcon"];
    icon.template = YES;
    button.image = icon;
    button.imagePosition = NSImageOnly;
    button.target = self;
    button.action = @selector(statusClicked:);
    button.toolTip = @"GHOrchestrator";
    button.accessibilityLabel = @"GHOrchestrator";
    button.accessibilityIdentifier = @"gho-status-item";

    __weak GHOFrontendPlatform *host = self;
    NSEventMask clicks = NSEventMaskLeftMouseDown | NSEventMaskRightMouseDown | NSEventMaskOtherMouseDown;
    self.globalMonitor = [NSEvent addGlobalMonitorForEventsMatchingMask:clicks handler:^(NSEvent *event) {
        if (host.dashboard.isVisible) [host send:DismissDashboard];
    }];
    self.localMonitor = [NSEvent addLocalMonitorForEventsMatchingMask:clicks | NSEventMaskKeyDown
        handler:^NSEvent *(NSEvent *event) {
            NSWindow *dashboard = host.dashboard;
            if (event.type == NSEventTypeKeyDown) {
                NSEventModifierFlags modifiers = event.modifierFlags & (NSEventModifierFlagCommand |
                    NSEventModifierFlagControl | NSEventModifierFlagOption | NSEventModifierFlagShift);
                if (modifiers == NSEventModifierFlagCommand &&
                    [event.charactersIgnoringModifiers isEqualToString:@","]) {
                    [host send:OpenSettings];
                    return nil;
                }
                if (event.keyCode == 53 && dashboard.isVisible && event.window == dashboard) {
                    [host send:DismissDashboard];
                    return nil;
                }
            } else if (dashboard.isVisible && event.window != dashboard && event.window != host.statusItem.button.window) {
                [host send:DismissDashboard];
            }
            return event;
        }];
    self.appearanceObserver = [NSWorkspace.sharedWorkspace.notificationCenter
        addObserverForName:NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification object:nil
        queue:NSOperationQueue.mainQueue usingBlock:^(NSNotification *note) { [host send:AppearanceChanged]; }];
}

- (void)observeSettings:(NSWindow *)window {
    NSNotificationCenter *center = NSNotificationCenter.defaultCenter;
    for (id observer in self.settingsObservers) [center removeObserver:observer];
    [self.settings removeObserver:self forKeyPath:@"visible" context:settingsVisibilityContext];
    self.settings = window;
    [window addObserver:self forKeyPath:@"visible" options:NSKeyValueObservingOptionNew context:settingsVisibilityContext];
    __weak GHOFrontendPlatform *host = self;
    NSMutableArray *observers = [NSMutableArray array];
    for (NSNotificationName name in @[NSWindowDidChangeOcclusionStateNotification,
         NSWindowDidBecomeKeyNotification, NSWindowDidResignKeyNotification,
         NSWindowDidMiniaturizeNotification, NSWindowDidDeminiaturizeNotification,
         NSWindowWillCloseNotification]) {
        [observers addObject:[center addObserverForName:name object:window queue:NSOperationQueue.mainQueue
            usingBlock:^(NSNotification *note) { [host send:WindowVisibility]; }]];
    }
    self.settingsObservers = observers;
}

- (void)observeValueForKeyPath:(NSString *)keyPath ofObject:(id)object
                       change:(NSDictionary<NSKeyValueChangeKey, id> *)change context:(void *)context {
    if (context == settingsVisibilityContext) {
        [self send:WindowVisibility];
    } else {
        [super observeValueForKeyPath:keyPath ofObject:object change:change context:context];
    }
}
@end

static GHOFrontendPlatform *platform;

static NSWindow *windowFor(void *view) {
    return [(__bridge NSView *)view window];
}

void gh_macos_install(void (*event)(int32_t)) {
#if FRONTEND_RENDER_FIXTURE
    NSString *appearance = NSProcessInfo.processInfo.environment[@"GHO_FRONTEND_FIXTURE_APPEARANCE"];
    if ([appearance isEqualToString:@"dark"]) NSApp.appearance = [NSAppearance appearanceNamed:NSAppearanceNameDarkAqua];
    if ([appearance isEqualToString:@"light"]) NSApp.appearance = [NSAppearance appearanceNamed:NSAppearanceNameAqua];
#endif
    platform = [GHOFrontendPlatform new];
    platform.event = event;
    [platform start];
}

void gh_macos_watch(void *view, bool dashboard) {
    NSWindow *window = windowFor(view);
    window.tabbingMode = NSWindowTabbingModeDisallowed;
    if (dashboard && [window isKindOfClass:NSPanel.class]) {
        NSPanel *panel = (NSPanel *)window;
        platform.dashboard = panel;
        panel.title = @"GHOrchestrator Dashboard";
        panel.titleVisibility = NSWindowTitleHidden;
        panel.titlebarAppearsTransparent = YES;
        [panel standardWindowButton:NSWindowCloseButton].hidden = YES;
        panel.becomesKeyOnlyIfNeeded = NO;
        panel.hidesOnDeactivate = NO;
        panel.movable = NO;
        panel.collectionBehavior = NSWindowCollectionBehaviorMoveToActiveSpace | NSWindowCollectionBehaviorFullScreenAuxiliary;
    } else {
        window.titleVisibility = NSWindowTitleHidden;
        [platform observeSettings:window];
    }
#if FRONTEND_RENDER_FIXTURE
    fprintf(stderr, "window role=%s id=%ld scale=%.2f\n", dashboard ? "dashboard" : "settings",
        (long)window.windowNumber, window.backingScaleFactor);
#endif
}

bool gh_macos_visible(void *view) {
    NSWindow *window = windowFor(view);
    return window.isVisible && !window.isMiniaturized;
}

static void placeDashboard(NSWindow *window, double height) {
    NSStatusBarButton *button = platform.statusItem.button;
    NSWindow *owner = button.window;
    NSScreen *screen = owner.screen;
    if (!screen) return;
    NSRect buttonRect = [owner convertRectToScreen:[button convertRect:button.bounds toView:nil]];
    NSRect work = screen.visibleFrame;
    CGFloat width = 440;
    height = MIN(height, NSHeight(work));
    CGFloat x = MIN(MAX(NSMidX(buttonRect) - width / 2, NSMinX(work)), MAX(NSMinX(work), NSMaxX(work) - width));
    CGFloat top = MAX(MIN(NSMinY(buttonRect) - 4, NSMaxY(work)), NSMinY(work) + height);
    if (!NSEqualSizes(window.contentView.frame.size, NSMakeSize(width, height))) {
        [window setContentSize:NSMakeSize(width, height)];
    }
    [window setFrameTopLeftPoint:NSMakePoint(x, top)];
    [window.contentView setNeedsDisplay:YES];
}

void gh_macos_resize_dashboard(void *view, double height) {
    // Let GPUI receive AppKit's resize notification on a fresh main-queue turn.
    __weak NSWindow *pending = windowFor(view);
    dispatch_async(dispatch_get_main_queue(), ^{
        if (pending) placeDashboard(pending, height);
    });
}

bool gh_macos_dashboard(void *view, bool show, double height, bool restoreFocus) {
    NSWindow *window = windowFor(view);
    if (show) {
        if (!platform.statusItem.button.window.screen) return false;
        if (!window.isVisible) {
            platform.previousApp = NSWorkspace.sharedWorkspace.frontmostApplication;
            platform.previousWindow = NSApp.keyWindow;
            [window makeKeyAndOrderFront:nil];
        }
        gh_macos_resize_dashboard(view, height);
        return window.isVisible;
    }
    bool wasVisible = window.isVisible;
    [window orderOut:nil];
    if (wasVisible && restoreFocus && NSApp.isActive) {
        if (platform.previousWindow.isVisible) {
            [platform.previousWindow makeKeyWindow];
        } else if (platform.previousApp.processIdentifier != NSProcessInfo.processInfo.processIdentifier) {
            [platform.previousApp activateWithOptions:0];
        }
    }
    platform.previousApp = nil;
    platform.previousWindow = nil;
    return false;
}

void gh_macos_show_settings(void *view) {
    NSWindow *window = windowFor(view);
    if (window.isMiniaturized) [window deminiaturize:nil];
    if (!window.isVisible) [window orderFront:nil];
}

void gh_macos_activate_settings(void *view) {
    NSWindow *window = windowFor(view);
    __weak NSWindow *pending = window;
    dispatch_async(dispatch_get_main_queue(), ^{
        NSWindow *visible = pending;
        if (!visible.isVisible) return;
        // A nonactivating status panel may have returned activation to another app.
        // This user-initiated Settings action must bring the regular window forward.
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
        [NSApp activateIgnoringOtherApps:YES];
#pragma clang diagnostic pop
        [visible makeKeyAndOrderFront:nil];
        dispatch_async(dispatch_get_main_queue(), ^{
            if (pending.isVisible && !pending.isKeyWindow) [pending makeKeyAndOrderFront:nil];
        });
    });
}

void gh_macos_set_dock(bool visible) {
    NSApplicationActivationPolicy desired = visible ? NSApplicationActivationPolicyRegular : NSApplicationActivationPolicyAccessory;
    if (NSApp.activationPolicy != desired) [NSApp setActivationPolicy:desired];
}

uint32_t gh_macos_appearance(void) {
    bool dark = [[NSApp.effectiveAppearance bestMatchFromAppearancesWithNames:
        @[NSAppearanceNameAqua, NSAppearanceNameDarkAqua]] isEqualToString:NSAppearanceNameDarkAqua];
    bool solid = NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceTransparency;
    if (@available(macOS 26, *)) {} else { solid = true; }
#if FRONTEND_RENDER_FIXTURE
    solid |= [NSProcessInfo.processInfo.environment[@"GHO_FRONTEND_FIXTURE_SOLID"] isEqualToString:@"1"];
#endif
    return (dark ? 1 : 0) | (solid ? 2 : 0);
}

void gh_macos_open_url(const char *raw) {
    NSString *text = [NSString stringWithUTF8String:raw];
    NSURLComponents *parts = [NSURLComponents componentsWithString:text];
    NSString *scheme = parts.scheme.lowercaseString;
    if (([scheme isEqualToString:@"https"] || [scheme isEqualToString:@"http"]) &&
        parts.host.length && !parts.user && !parts.password && parts.URL) {
#if FRONTEND_RENDER_FIXTURE
        fprintf(stderr, "browser target %s\n", raw);
#else
        [NSWorkspace.sharedWorkspace openURL:parts.URL];
#endif
    }
}

void gh_macos_copy(const char *text) {
    [NSPasteboard.generalPasteboard clearContents];
    [NSPasteboard.generalPasteboard setString:[NSString stringWithUTF8String:text] forType:NSPasteboardTypeString];
}

bool gh_macos_symbol(const char *name, uint32_t color, uint8_t *pixels) {
    NSString *symbol = [NSString stringWithUTF8String:name];
    NSImage *image = [NSImage imageWithSystemSymbolName:symbol accessibilityDescription:nil];
    if (!image) return false;
    image = [image imageWithSymbolConfiguration:
        [NSImageSymbolConfiguration configurationWithPointSize:26 weight:NSFontWeightMedium]];
    CGColorSpaceRef space = CGColorSpaceCreateDeviceRGB();
    CGContextRef bitmap = CGBitmapContextCreate(pixels, 32, 32, 8, 128, space,
        (CGBitmapInfo)kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big);
    CGColorSpaceRelease(space);
    if (!bitmap) return false;
    NSGraphicsContext *context = [NSGraphicsContext graphicsContextWithCGContext:bitmap flipped:NO];
    [NSGraphicsContext saveGraphicsState];
    NSGraphicsContext.currentContext = context;
    CGFloat scale = MIN(30 / image.size.width, 30 / image.size.height);
    NSSize size = NSMakeSize(image.size.width * scale, image.size.height * scale);
    NSRect target = NSMakeRect((32 - size.width) / 2, (32 - size.height) / 2, size.width, size.height);
    [image drawInRect:target];
    [NSGraphicsContext restoreGraphicsState];
    CGContextRelease(bitmap);
    for (size_t index = 0; index < 32 * 32 * 4; index += 4) {
        pixels[index] = color & 0xff;
        pixels[index + 1] = (color >> 8) & 0xff;
        pixels[index + 2] = (color >> 16) & 0xff;
    }
    return true;
}

int32_t gh_macos_compare_names(const char *left, const char *right) {
    NSString *first = [NSString stringWithUTF8String:left];
    NSString *second = [NSString stringWithUTF8String:right];
    return (int32_t)[first localizedStandardCompare:second];
}

#if FRONTEND_RENDER_FIXTURE
#if FRONTEND_LOOPBACK_FIXTURE
extern void gh_macos_loopback_control(int32_t operation);
#endif

void gh_macos_fixture_control(int32_t operation) {
#if FRONTEND_LOOPBACK_FIXTURE
    gh_macos_loopback_control(operation);
#endif
}

void gh_macos_fixture_status(void) {
    [platform.statusItem.button performClick:nil];
}

void gh_macos_fixture_key(uint16_t key, uint32_t modifiers) {
    NSWindow *window = NSApp.keyWindow;
    if (!window) return;
    unichar character = key == 43 ? ',' : key == 48 ? '\t' : key == 36 ? '\r' : 0x1b;
    NSString *characters = [NSString stringWithCharacters:&character length:1];
    NSEventModifierFlags flags = (modifiers & 1 ? NSEventModifierFlagCommand : 0)
        | (modifiers & 2 ? NSEventModifierFlagShift : 0);
    NSEvent *event = [NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint
        modifierFlags:flags timestamp:NSProcessInfo.processInfo.systemUptime
        windowNumber:window.windowNumber context:nil characters:characters charactersIgnoringModifiers:characters
        isARepeat:NO keyCode:key];
    [NSApp postEvent:event atStart:NO];
}

void gh_macos_fixture_click(bool dashboard, double x, double y) {
    NSWindow *window = dashboard ? platform.dashboard : platform.settings;
    NSView *view = window.contentView;
    if (!window.isVisible || x < 0 || y < 0 || x >= NSWidth(view.bounds) || y >= NSHeight(view.bounds)) return;
    NSPoint location = [view convertPoint:
        NSMakePoint(x, view.isFlipped ? y : NSHeight(view.bounds) - y) toView:nil];
    for (NSNumber *type in @[@(NSEventTypeMouseMoved), @(NSEventTypeLeftMouseDown), @(NSEventTypeLeftMouseUp)]) {
        NSEvent *event = [NSEvent mouseEventWithType:type.unsignedIntegerValue location:location modifierFlags:0
            timestamp:NSProcessInfo.processInfo.systemUptime windowNumber:window.windowNumber context:nil
            eventNumber:0 clickCount:1 pressure:1.0];
        [NSApp postEvent:event atStart:NO];
    }
}

void gh_macos_fixture_order_out(void *view) {
    [windowFor(view) orderOut:nil];
}

void gh_macos_fixture_focus(void) {
    fprintf(stderr, "focus key=%s dock=%s responder=%s active=%d settings-visible=%d settings-can-key=%d\n",
        NSApp.keyWindow.title.UTF8String ?: "",
        NSApp.activationPolicy == NSApplicationActivationPolicyRegular ? "visible" : "hidden",
        NSStringFromClass(NSApp.keyWindow.firstResponder.class).UTF8String ?: "",
        NSApp.isActive, platform.settings.isVisible, platform.settings.canBecomeKeyWindow);
}
#endif
