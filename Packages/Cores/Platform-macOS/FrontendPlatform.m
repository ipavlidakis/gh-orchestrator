#import "FrontendPlatform.h"
#import <AppKit/AppKit.h>
#import <objc/runtime.h>

#if __MAC_OS_X_VERSION_MAX_ALLOWED >= 260000
API_AVAILABLE(macos(26.0))
@interface GHODashboardGlass : NSGlassEffectView
@property NSArray<NSImageView *> *icons;
@end

static const CGFloat dashboardToolbarRadius = 13;

static NSRect dashboardGlassFrame(NSView *root, double x, double y, double width, double height) {
    return NSMakeRect(x, root.isFlipped ? y : NSHeight(root.bounds) - y - height, width, height);
}

static void setGlassOutline(CALayer *layer, uint32_t rgba) {
    layer.borderWidth = (rgba & 255) ? 2 : 0;
    layer.borderColor = [NSColor colorWithSRGBRed:((rgba >> 24) & 255) / 255.
        green:((rgba >> 16) & 255) / 255. blue:((rgba >> 8) & 255) / 255.
        alpha:(rgba & 255) / 255.].CGColor;
}

@implementation GHODashboardGlass
- (NSView *)hitTest:(NSPoint)point { return nil; }
- (BOOL)isAccessibilityElement { return NO; }
- (NSArray *)accessibilityChildren { return @[]; }
@end
#endif

enum { StatusClick = 1, OpenSettings, DismissDashboard, AppearanceChanged, WindowVisibility };

@interface GHOFrontendPlatform : NSObject
@property NSStatusItem *statusItem;
@property (weak) NSWindow *dashboard;
@property NSView *dashboardGlass;
@property NSView *categoryGlass;
@property NSView *dashboardMaterial;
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

static NSString *const viewerTabs = @"GHOrchestratorViewer";
// The title row and the top of its traffic lights, as WindowChrome tells GPUI to draw them.
static const CGFloat chromeHeight = 52, chromeLightTop = 19;
static void *viewerTabsContext = &viewerTabsContext;

// What the native tab bar takes from the content. 0 without a tab bar.
static CGFloat tabBarHeight(NSWindow *window) {
    if (!window.tabGroup.isTabBarVisible) return 0;
    CGFloat covered = NSHeight(window.contentView.frame) - NSHeight(window.contentLayoutRect);
    // In full screen the title bar is not part of the content.
    if (window.styleMask & NSWindowStyleMaskFullScreen) return MAX(0, covered);
    CGFloat title = NSHeight([NSWindow frameRectForContentRect:NSZeroRect
        styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskClosable]);
    return MAX(0, covered - title);
}

// GPUI makes the title bar as high as the toolbar, which puts the tab bar over the toolbar.
// The tab bar keeps to the bottom of the title bar, so a higher one puts it below the toolbar.
@interface GHOViewerTabs : NSObject
@property (weak) NSWindow *window;
@property CGFloat bar;
@property BOOL pending;
@property NSMutableArray *observers;
@end

@implementation GHOViewerTabs
- (void)start:(NSWindow *)window {
    self.window = window;
    self.observers = [NSMutableArray array];
    __weak GHOViewerTabs *tabs = self;
    NSNotificationCenter *center = NSNotificationCenter.defaultCenter;
    NSButton *zoom = [window standardWindowButton:NSWindowZoomButton];
    // GPUI places the title bar first and the zoom button last.
    for (NSView *view in @[zoom, zoom.superview.superview]) {
        [self.observers addObject:[center addObserverForName:NSViewFrameDidChangeNotification object:view
            queue:nil usingBlock:^(NSNotification *note) { [tabs schedule]; }]];
    }
    [self.observers addObject:[center addObserverForName:NSWindowWillCloseNotification object:window
        queue:nil usingBlock:^(NSNotification *note) { [tabs stop]; }]];
    [window addObserver:self forKeyPath:@"contentLayoutRect" options:0 context:viewerTabsContext];
}

- (void)stop {
    if (!self.observers) return;
    for (id observer in self.observers) [NSNotificationCenter.defaultCenter removeObserver:observer];
    self.observers = nil;
    [self.window removeObserver:self forKeyPath:@"contentLayoutRect" context:viewerTabsContext];
}

- (void)observeValueForKeyPath:(NSString *)keyPath ofObject:(id)object
                       change:(NSDictionary<NSKeyValueChangeKey, id> *)change context:(void *)context {
    if (context == viewerTabsContext) {
        [self schedule];
    } else {
        [super observeValueForKeyPath:keyPath ofObject:object change:change context:context];
    }
}

// After AppKit and GPUI have finished their own layout.
- (void)schedule {
    if (self.pending) return;
    self.pending = YES;
    dispatch_async(dispatch_get_main_queue(), ^{
        self.pending = NO;
        [self layout];
    });
}

- (void)layout {
    NSWindow *window = self.window;
    if (!window) return;
    CGFloat bar = tabBarHeight(window);
    BOOL changed = bar != self.bar;
    self.bar = bar;
    // A window that never had tabs stays as GPUI laid it out.
    if ((bar > 0 || changed) && !(window.styleMask & NSWindowStyleMaskFullScreen)) {
        NSView *container = [window standardWindowButton:NSWindowCloseButton].superview.superview;
        NSRect frame = container.frame;
        frame.size.height = chromeHeight + bar;
        frame.origin.y = NSHeight(window.frame) - frame.size.height;
        if (!NSEqualRects(container.frame, frame)) container.frame = frame;
        for (NSNumber *kind in @[@(NSWindowCloseButton), @(NSWindowMiniaturizeButton), @(NSWindowZoomButton)]) {
            NSButton *button = [window standardWindowButton:kind.unsignedIntegerValue];
            NSPoint origin = NSMakePoint(NSMinX(button.frame), bar + chromeLightTop);
            if (!NSEqualPoints(button.frame.origin, origin)) [button setFrameOrigin:origin];
        }
    }
    // The content keeps its size, so GPUI needs a reason to draw again.
    if (changed) [platform send:AppearanceChanged];
}
@end

// GPUI hides the tab bar of its windows, for apps that draw their own. A viewer gets the one
// of AppKit back.
static void showNativeTabBar(Class windowClass) {
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        SEL add = @selector(addTitlebarAccessoryViewController:);
        void (*native)(id, SEL, id) = (void *)class_getMethodImplementation(NSWindow.class, add);
        __block void (*hiding)(id, SEL, id);
        hiding = (void *)method_setImplementation(class_getInstanceMethod(windowClass, add),
            imp_implementationWithBlock(^(NSWindow *window, NSTitlebarAccessoryViewController *accessory) {
                BOOL viewer = window.tabbingMode == NSWindowTabbingModeAutomatic;
                (viewer ? native : hiding)(window, add, accessory);
            }));
    });
}

// A new viewer joins the tabs of another one when the system setting says so.
static void joinViewerTabs(NSWindow *window) {
    // A viewer gets the identifier when it first shows.
    if (window.tabbingMode != NSWindowTabbingModeAutomatic || [window.tabbingIdentifier isEqualToString:viewerTabs]) return;
    window.tabbingIdentifier = viewerTabs;
    NSWindowUserTabbingPreference preference = NSWindow.userTabbingPreference;
    if (preference == NSWindowUserTabbingPreferenceManual) return;
    NSMutableArray<NSWindow *> *hosts = [NSApp.orderedWindows mutableCopy];
    if (NSApp.mainWindow) [hosts insertObject:NSApp.mainWindow atIndex:0];
    for (NSWindow *host in hosts) {
        if (host == window || !host.isVisible || ![host.tabbingIdentifier isEqualToString:viewerTabs]) continue;
        if (preference == NSWindowUserTabbingPreferenceInFullScreen && !(host.styleMask & NSWindowStyleMaskFullScreen)) continue;
        [(host.tabGroup.windows.lastObject ?: host) addTabbedWindow:window ordered:NSWindowAbove];
        return;
    }
}

static NSWindow *windowFor(void *view) {
    return [(__bridge NSView *)view window];
}

// A named pasteboard is for checks, which leave the general one alone.
void gh_macos_copy_rich(const char *pasteboard, const char *text, const char *html) {
    NSPasteboard *board = pasteboard ? [NSPasteboard pasteboardWithName:@(pasteboard)] : NSPasteboard.generalPasteboard;
    NSString *plain = [NSString stringWithUTF8String:text];
    NSString *rich = [NSString stringWithUTF8String:html];
    if (!plain || !rich) { return; }
    [board clearContents];
    [board setString:rich forType:NSPasteboardTypeHTML];
    [board setString:plain forType:NSPasteboardTypeString];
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
        panel.excludedFromWindowsMenu = YES;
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

void gh_macos_tab_viewer(void *view) {
    NSWindow *window = windowFor(view);
    window.tabbingMode = NSWindowTabbingModeAutomatic;
    showNativeTabBar(window.class);
    GHOViewerTabs *tabs = [GHOViewerTabs new];
    [tabs start:window];
    objc_setAssociatedObject(window, viewerTabsContext, tabs, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
}

double gh_macos_tab_bar_height(void *view) {
    return tabBarHeight(windowFor(view));
}

bool gh_macos_dashboard_has_glass(void) {
#if FRONTEND_RENDER_FIXTURE
    if (getenv("GHO_FRONTEND_FIXTURE_SOLID_DASHBOARD")) return false;
#endif
#if __MAC_OS_X_VERSION_MAX_ALLOWED >= 260000
    if (@available(macOS 26.0, *)) {
        return !NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceTransparency;
    }
#endif
    return false;
}

void gh_macos_dashboard_glass(double x, double y, double width, double height, bool filtered, bool warning) {
#if __MAC_OS_X_VERSION_MAX_ALLOWED >= 260000
    if (@available(macOS 26.0, *)) {
        NSView *root = platform.dashboard.contentView;
        BOOL supported = root && width > 0 && gh_macos_dashboard_has_glass();
        if (!supported) {
            [platform.dashboardMaterial removeFromSuperview];
            platform.dashboardMaterial = nil;
            [platform.dashboardGlass removeFromSuperview];
            platform.dashboardGlass = nil;
            return;
        }

        if (platform.dashboardMaterial.superview != root) {
            [platform.dashboardMaterial removeFromSuperview];
            GHODashboardGlass *material = [[GHODashboardGlass alloc] initWithFrame:root.bounds];
            material.cornerRadius = 12;
            material.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
            [root addSubview:material positioned:NSWindowBelow relativeTo:nil];
            platform.dashboardMaterial = material;
        }

        NSRect frame = dashboardGlassFrame(root, x, y, width, height);
        GHODashboardGlass *glass = (GHODashboardGlass *)platform.dashboardGlass;
        if (!glass) {
            glass = [[GHODashboardGlass alloc] initWithFrame:frame];
            glass.cornerRadius = dashboardToolbarRadius;
            NSView *content = [[NSView alloc] initWithFrame:glass.bounds];
            NSMutableArray<NSImageView *> *icons = [NSMutableArray array];
            for (NSString *symbol in @[@"line.3.horizontal.decrease", @"arrow.up.arrow.down", @"ellipsis", @"exclamationmark.triangle"]) {
                NSImageView *icon = [NSImageView new];
                icon.image = [[NSImage imageWithSystemSymbolName:symbol accessibilityDescription:nil]
                    imageWithSymbolConfiguration:[NSImageSymbolConfiguration configurationWithPointSize:14 weight:NSFontWeightMedium]];
                icon.imageScaling = NSImageScaleNone;
                icon.wantsLayer = YES;
                icon.layer.cornerRadius = 11;
                [content addSubview:icon];
                [icons addObject:icon];
            }
            glass.icons = icons;
            glass.contentView = content;
            platform.dashboardGlass = glass;
        }
        if (glass.superview != root) [root addSubview:glass positioned:NSWindowAbove relativeTo:nil];
        if (!NSEqualRects(glass.frame, frame)) glass.frame = frame;
        for (NSUInteger index = 0; index < glass.icons.count; index++) {
            NSImageView *icon = glass.icons[index];
            NSUInteger slot = index == 3 ? 0 : index + (warning ? 1 : 0);
            icon.frame = NSMakeRect(4 + slot * 38, (height - 22) / 2, 22, 22);
            if (index == 3) {
                icon.hidden = !warning;
                icon.contentTintColor = NSColor.systemOrangeColor;
            } else {
                icon.contentTintColor = index == 0 && filtered ? NSColor.controlAccentColor : NSColor.labelColor;
            }
        }
    }
#endif
}

void gh_macos_dashboard_glass_outline(uint8_t index, uint32_t rgba) {
#if __MAC_OS_X_VERSION_MAX_ALLOWED >= 260000
    if (@available(macOS 26.0, *)) {
        GHODashboardGlass *glass = (GHODashboardGlass *)platform.dashboardGlass;
        if (index >= glass.icons.count) return;
        setGlassOutline(glass.icons[index].layer, rgba);
    }
#endif
}

void gh_macos_dashboard_category_glass(double x, double y, double width, double height, const char *selection) {
#if __MAC_OS_X_VERSION_MAX_ALLOWED >= 260000
    if (@available(macOS 26.0, *)) {
        NSView *root = platform.dashboard.contentView;
        if (!root || width <= 0 || !gh_macos_dashboard_has_glass()) {
            [platform.categoryGlass removeFromSuperview];
            platform.categoryGlass = nil;
            return;
        }

        NSRect frame = dashboardGlassFrame(root, x, y, width, height);
        GHODashboardGlass *glass = (GHODashboardGlass *)platform.categoryGlass;
        if (!glass) {
            glass = [[GHODashboardGlass alloc] initWithFrame:frame];
            glass.cornerRadius = dashboardToolbarRadius;

            NSImageView *chevron = [NSImageView new];
            chevron.image = [[NSImage imageWithSystemSymbolName:@"chevron.up.chevron.down" accessibilityDescription:nil]
                imageWithSymbolConfiguration:[NSImageSymbolConfiguration configurationWithPointSize:11 weight:NSFontWeightMedium]];
            chevron.contentTintColor = NSColor.secondaryLabelColor;

            NSTextField *label = [NSTextField labelWithString:@""];
            label.lineBreakMode = NSLineBreakByTruncatingTail;
            label.font = [NSFont systemFontOfSize:13];
            NSView *content = [[NSView alloc] initWithFrame:glass.bounds];
            content.wantsLayer = YES;
            content.layer.cornerRadius = dashboardToolbarRadius;
            [content addSubview:label];
            [content addSubview:chevron];
            glass.contentView = content;
            platform.categoryGlass = glass;
        }
        if (glass.superview != root) [root addSubview:glass positioned:NSWindowAbove relativeTo:nil];
        if (!NSEqualRects(glass.frame, frame)) glass.frame = frame;
        NSTextField *label = (NSTextField *)glass.contentView.subviews[0];
        NSImageView *chevron = (NSImageView *)glass.contentView.subviews[1];
        NSString *title = [NSString stringWithUTF8String:selection];
        if (![label.stringValue isEqualToString:title]) label.stringValue = title;
        label.frame = NSMakeRect(13, (height - 16) / 2, width - 41, 16);
        chevron.frame = NSMakeRect(width - 23, (height - 16) / 2, 16, 16);
    }
#endif
}

void gh_macos_dashboard_category_glass_outline(uint32_t rgba) {
#if __MAC_OS_X_VERSION_MAX_ALLOWED >= 260000
    if (@available(macOS 26.0, *)) {
        GHODashboardGlass *glass = (GHODashboardGlass *)platform.categoryGlass;
        setGlassOutline(glass.contentView.layer, rgba);
    }
#endif
}

bool gh_macos_visible(void *view) {
    NSWindow *window = windowFor(view);
    // A tab behind the selected one is still open on screen.
    NSWindow *shown = window.tabGroup.selectedWindow ?: window;
    return shown.isVisible && !shown.isMiniaturized;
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
    joinViewerTabs(window);
    if (window.tabGroup.windows.count > 1) window.tabGroup.selectedWindow = window;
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

// The items of the windows menu, which AppKit also shows in the Dock menu. With `choose`,
// it also performs the item whose title contains that text, as a click does.
void gh_macos_fixture_windows(const char *choose) {
    NSMenu *menu = NSApp.windowsMenu;
    fprintf(stderr, "windows menu items=%ld\n", (long)menu.numberOfItems);
    for (NSInteger index = 0; index < menu.numberOfItems; index++) {
        NSMenuItem *item = menu.itemArray[index];
        NSWindow *window = [item.target isKindOfClass:NSWindow.class] ? item.target : nil;
        fprintf(stderr, "windows menu title=\"%s\" action=%s target=%ld visible=%d miniaturized=%d key=%d\n",
            item.title.UTF8String, item.action ? sel_getName(item.action) : "none", (long)window.windowNumber,
            window.isVisible, window.isMiniaturized, window && window == NSApp.keyWindow);
        if (choose && [item.title containsString:@(choose)]) [menu performActionForItemAtIndex:index];
    }
}

void gh_macos_fixture_order_out(void *view) {
    [windowFor(view) orderOut:nil];
}

void gh_macos_fixture_detach_tab(void *view) {
    NSWindow *window = windowFor(view);
    NSArray<NSWindow *> *tabs = window.tabbedWindows;
    [window moveTabToNewWindow:nil];
    // On screen, the tabs that come to the front report it and GPUI draws them again.
    // The covered windows of quiet mode report nothing.
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, NSEC_PER_SEC), dispatch_get_main_queue(), ^{
        for (NSWindow *tab in tabs) {
            [NSNotificationCenter.defaultCenter postNotificationName:NSWindowDidChangeOcclusionStateNotification object:tab];
        }
    });
}

void gh_macos_fixture_focus(void) {
    fprintf(stderr, "focus key=%s dock=%s responder=%s active=%d settings-visible=%d settings-can-key=%d\n",
        NSApp.keyWindow.title.UTF8String ?: "",
        NSApp.activationPolicy == NSApplicationActivationPolicyRegular ? "visible" : "hidden",
        NSStringFromClass(NSApp.keyWindow.firstResponder.class).UTF8String ?: "",
        NSApp.isActive, platform.settings.isVisible, platform.settings.canBecomeKeyWindow);
}
#endif
