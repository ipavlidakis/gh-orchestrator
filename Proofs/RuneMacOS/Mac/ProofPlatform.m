#import <AppKit/AppKit.h>
#import <WebKit/WebKit.h>
#import <time.h>
#import "ProofPlatform.h"

static ProofAction applicationAction;
static NSStatusItem *statusItem;
static __weak NSWindow *dashboard;
static __weak NSWindow *settings;
static __weak NSWindow *viewer;
static id localMonitor;
static id globalMonitor;
static id appearanceObserver;
static NSMutableDictionary<NSNumber *, NSArray *> *windowObservers;
static bool savedDock;
static bool dockRefreshQueued;
static bool runeDocumentTabHandoff;
static bool backwardEntry;
static double sequentialEntryTime;
static bool routeDocumentTab(NSEvent *event);

void proof_enable_rune_document_tab_handoff(void) {
    runeDocumentTabHandoff = true;
}

void proof_log(const char *event) {
    fprintf(stderr, "%llu %s\n", clock_gettime_nsec_np(CLOCK_UPTIME_RAW), event);
}

static void sendAction(int action) {
    if (applicationAction) applicationAction(action, 0, 0, 0, 0, 0, 0);
}

static bool showing(NSWindow *window) {
    return window.isVisible && !window.isMiniaturized;
}

static void refreshDock(void) {
    dockRefreshQueued = false;
    bool visible = savedDock || showing(settings) || showing(viewer);
    NSApplicationActivationPolicy policy = visible ? NSApplicationActivationPolicyRegular : NSApplicationActivationPolicyAccessory;
    if (NSApp.activationPolicy != policy) {
        [NSApp setActivationPolicy:policy];
        proof_log(visible ? "dock-show" : "dock-hide");
    }
}

static void scheduleDockRefresh(void) {
    if (dockRefreshQueued) return;
    dockRefreshQueued = true;
    dispatch_async(dispatch_get_main_queue(), ^{ refreshDock(); });
}

void proof_sync_dock(bool saved) {
    savedDock = saved;
    scheduleDockRefresh();
}

@interface ProofStatusTarget : NSObject
@end
@implementation ProofStatusTarget
- (void)clicked:(id)sender {
    NSStatusBarButton *button = statusItem.button;
    NSSize size = button.image.size;
    NSAppearanceName appearance = [button.effectiveAppearance bestMatchFromAppearancesWithNames:
        @[NSAppearanceNameAqua, NSAppearanceNameDarkAqua]];
    fprintf(stderr, "%llu status-glyph appearance=%s template=%d image-only=%d intrinsic=%.1fx%.1f scale=%.2f\n",
            clock_gettime_nsec_np(CLOCK_UPTIME_RAW), appearance.UTF8String, button.image.isTemplate,
            button.imagePosition == NSImageOnly, size.width, size.height, button.window.backingScaleFactor);
    proof_log("status-click");
    sendAction(ProofStatus);
}
@end
static ProofStatusTarget *statusTarget;

static void fixtureKey(unsigned short key, NSString *characters, NSEventModifierFlags modifiers) {
    NSWindow *window = NSApp.keyWindow;
    if (window != dashboard && window != settings && window != viewer) return;
    if (!window) return;
    proof_log("app-queued-key");
    for (NSNumber *type in @[@(NSEventTypeKeyDown), @(NSEventTypeKeyUp)]) {
        NSEvent *event = [NSEvent keyEventWithType:type.unsignedIntegerValue
            location:NSZeroPoint modifierFlags:modifiers timestamp:NSProcessInfo.processInfo.systemUptime
            windowNumber:window.windowNumber context:nil characters:characters
            charactersIgnoringModifiers:characters isARepeat:NO keyCode:key];
        [NSApp postEvent:event atStart:NO];
    }
}

static bool fixtureContains(NSView *view, double x, double y) {
    return isfinite(x) && isfinite(y) && x >= 0 && y >= 0 && x < NSWidth(view.bounds) && y < NSHeight(view.bounds);
}

static void fixtureMouse(NSWindow *window, NSEventType type, double x, double y) {
    NSView *view = window.contentView;
    NSPoint fromTop = NSMakePoint(x, view.isFlipped ? y : NSHeight(view.bounds) - y);
    NSPoint point = [view convertPoint:fromTop toView:nil];
    NSEvent *event = [NSEvent mouseEventWithType:type
        location:point modifierFlags:0 timestamp:NSProcessInfo.processInfo.systemUptime
        windowNumber:window.windowNumber context:nil eventNumber:0 clickCount:1 pressure:1.0];
    [NSApp postEvent:event atStart:NO];
}

static void fixtureClick(int role, double x, double y) {
    NSWindow *window = role == ProofDashboard ? dashboard : role == ProofPreferences ? settings : viewer;
    if (!showing(window) || !fixtureContains(window.contentView, x, y)) return;
    proof_log("app-queued-mouse");
    fixtureMouse(window, NSEventTypeMouseMoved, x, y);
    fixtureMouse(window, NSEventTypeLeftMouseDown, x, y);
    fixtureMouse(window, NSEventTypeLeftMouseUp, x, y);
}

static void fixtureDrag(double x, double y, double endX, double endY) {
    NSWindow *window = viewer;
    if (!showing(window) || !fixtureContains(window.contentView, x, y) ||
        !fixtureContains(window.contentView, endX, endY)) return;
    proof_log("app-queued-viewer-drag");
    fixtureMouse(window, NSEventTypeMouseMoved, x, y);
    fixtureMouse(window, NSEventTypeLeftMouseDown, x, y);
    for (int step = 1; step <= 8; step++) {
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, step * 30 * NSEC_PER_MSEC), dispatch_get_main_queue(), ^{
            if (viewer != window || !showing(window)) return;
            double fraction = step / 8.0;
            fixtureMouse(window, NSEventTypeLeftMouseDragged, x + (endX - x) * fraction, y + (endY - y) * fraction);
            if (step == 8) fixtureMouse(window, NSEventTypeLeftMouseUp, endX, endY);
        });
    }
}

static void reportFixtureFocus(void) {
    NSWindow *window = NSApp.keyWindow;
    if (!window || (window != dashboard && window != settings && window != viewer)) return;
    id focused = [NSApp accessibilityFocusedUIElement];
    NSString *role = [focused respondsToSelector:@selector(accessibilityRole)] ? [focused accessibilityRole] : nil;
    NSString *label = [focused respondsToSelector:@selector(accessibilityLabel)] ? [focused accessibilityLabel] : nil;
    NSString *title = [focused respondsToSelector:@selector(accessibilityTitle)] ? [focused accessibilityTitle] : nil;
    fprintf(stderr, "%llu fixture-focus responder=%s role=%s label=%s title=%s\n",
            clock_gettime_nsec_np(CLOCK_UPTIME_RAW), NSStringFromClass(window.firstResponder.class).UTF8String,
            (role ?: @"").UTF8String, (label ?: @"").UTF8String, (title ?: @"").UTF8String);
}

void proof_install_status_item(ProofAction action) {
    NSCAssert(NSThread.isMainThread, @"AppKit is main-thread only");
    NSApplication *app = NSApplication.sharedApplication;
    applicationAction = action;
    windowObservers = [NSMutableDictionary dictionary];
    statusItem = [NSStatusBar.systemStatusBar statusItemWithLength:NSVariableStatusItemLength];
    statusTarget = [ProofStatusTarget new];
    NSStatusBarButton *button = statusItem.button;
    button.target = statusTarget;
    button.action = @selector(clicked:);
    NSURL *iconURL = [NSBundle.mainBundle URLForResource:@"MenuBarIcon" withExtension:@"pdf"];
    NSImage *icon = iconURL ? [[NSImage alloc] initWithContentsOfURL:iconURL] : nil;
    NSCAssert(icon != nil, @"The toolkit fixture must bundle the stock menu bar icon");
    icon.template = YES;
    button.image = icon;
    button.imagePosition = NSImageOnly;
    button.toolTip = @"GHOrchestrator toolkit fixture";
    [button setAccessibilityIdentifier:@"gho-toolkit-fixture-status"];
    [button setAccessibilityLabel:@"GHOrchestrator toolkit fixture"];
    NSWorkspace *workspace = NSWorkspace.sharedWorkspace;
    appearanceObserver = [workspace.notificationCenter
        addObserverForName:NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification object:nil
        queue:NSOperationQueue.mainQueue usingBlock:^(NSNotification *note) { sendAction(ProofAppearance); }];

    NSEventMask click = NSEventMaskLeftMouseDown | NSEventMaskRightMouseDown | NSEventMaskOtherMouseDown;
    globalMonitor = [NSEvent addGlobalMonitorForEventsMatchingMask:click handler:^(NSEvent *event) {
        if (showing(dashboard)) sendAction(ProofDismiss);
    }];
    localMonitor = [NSEvent addLocalMonitorForEventsMatchingMask:click | NSEventMaskKeyDown handler:^NSEvent *(NSEvent *event) {
        if (event.type == NSEventTypeKeyDown) {
            NSEventModifierFlags modifiers = event.modifierFlags & (NSEventModifierFlagCommand |
                NSEventModifierFlagControl | NSEventModifierFlagOption | NSEventModifierFlagShift);
            if (runeDocumentTabHandoff && event.keyCode == 48 &&
                (modifiers == 0 || modifiers == NSEventModifierFlagShift)) {
                if (routeDocumentTab(event)) return nil;
                backwardEntry = modifiers == NSEventModifierFlagShift;
                sequentialEntryTime = NSProcessInfo.processInfo.systemUptime;
            } else {
                sequentialEntryTime = 0;
            }
            if (modifiers == NSEventModifierFlagCommand && [event.charactersIgnoringModifiers isEqualToString:@","]) {
                sendAction(ProofSettings);
                return nil;
            }
            if (event.keyCode == 53 && showing(dashboard) && (event.window == dashboard || app.keyWindow == dashboard)) {
                sendAction(ProofDismiss);
                return nil;
            }
        } else {
            sequentialEntryTime = 0;
            if (showing(dashboard) && event.window != dashboard && event.window != statusItem.button.window)
                sendAction(ProofDismiss);
        }
        return event;
    }];
    proof_log("status-installed");
    if (getenv("GHO_PROOF_DRIVER")) {
        // Driver commands only affect this fixture process. Never drive global input here.
        dispatch_async(dispatch_get_global_queue(QOS_CLASS_UTILITY, 0), ^{
            char command[64];
            while (fgets(command, sizeof(command), stdin)) {
                int event = 0;
                if (strcmp(command, "open\n") == 0) event = ProofDriveOpen;
                if (strcmp(command, "conversation\n") == 0) event = ProofDriveConversation;
                if (strcmp(command, "review\n") == 0) event = ProofDriveReview;
                if (strcmp(command, "replace\n") == 0) event = ProofDriveReplace;
                if (strcmp(command, "capture\n") == 0) event = ProofDriveCapture;
                if (strcmp(command, "settings\n") == 0) event = ProofSettings;
                if (strcmp(command, "status\n") == 0) {
                    dispatch_async(dispatch_get_main_queue(), ^{ [statusItem.button performClick:nil]; });
                }
                if (strcmp(command, "dismiss\n") == 0) event = ProofDismiss;
                if (strcmp(command, "files\n") == 0) event = ProofDriveFiles;
                if (strcmp(command, "close\n") == 0) event = ProofDriveClose;
                if (strcmp(command, "quit\n") == 0) event = ProofDriveQuit;
                if (strcmp(command, "tab\n") == 0) {
                    dispatch_async(dispatch_get_main_queue(), ^{ fixtureKey(48, @"\t", 0); });
                }
                if (strcmp(command, "backtab\n") == 0) {
                    dispatch_async(dispatch_get_main_queue(), ^{ fixtureKey(48, @"\t", NSEventModifierFlagShift); });
                }
                if (strcmp(command, "escape\n") == 0) {
                    dispatch_async(dispatch_get_main_queue(), ^{ fixtureKey(53, @"\x1b", 0); });
                }
                if (strcmp(command, "settings-key\n") == 0) {
                    dispatch_async(dispatch_get_main_queue(), ^{ fixtureKey(43, @",", NSEventModifierFlagCommand); });
                }
                if (strcmp(command, "enter\n") == 0) {
                    dispatch_async(dispatch_get_main_queue(), ^{ fixtureKey(36, @"\r", 0); });
                }
                if (strcmp(command, "draft-key\n") == 0) {
                    dispatch_async(dispatch_get_main_queue(), ^{ fixtureKey(0, @"a", 0); });
                }
                if (strcmp(command, "focus\n") == 0) {
                    dispatch_async(dispatch_get_main_queue(), ^{ reportFixtureFocus(); });
                }
                int role = 0;
                double x = 0, y = 0;
                if (sscanf(command, "click %d %lf %lf", &role, &x, &y) == 3 && role >= ProofDashboard && role <= ProofViewer) {
                    dispatch_async(dispatch_get_main_queue(), ^{ fixtureClick(role, x, y); });
                }
                double endX = 0, endY = 0;
                if (sscanf(command, "drag %lf %lf %lf %lf", &x, &y, &endX, &endY) == 4) {
                    dispatch_async(dispatch_get_main_queue(), ^{ fixtureDrag(x, y, endX, endY); });
                }
                if (event) dispatch_async(dispatch_get_main_queue(), ^{
                    if (event == ProofDriveOpen) proof_log("dashboard-requested");
                    sendAction(event);
                });
                if (event == ProofDriveQuit) break;
            }
        });
    }
}

void proof_remove_status_item(void) {
    applicationAction = NULL;
    if (localMonitor) [NSEvent removeMonitor:localMonitor];
    if (globalMonitor) [NSEvent removeMonitor:globalMonitor];
    if (appearanceObserver) [NSWorkspace.sharedWorkspace.notificationCenter removeObserver:appearanceObserver];
    for (NSArray *observers in windowObservers.allValues) {
        for (id observer in observers) [NSNotificationCenter.defaultCenter removeObserver:observer];
    }
    [windowObservers removeAllObjects];
    if (statusItem) [NSStatusBar.systemStatusBar removeStatusItem:statusItem];
    statusItem = nil;
}

ProofAnchor proof_dashboard_anchor(double width, double height) {
    NSStatusBarButton *button = statusItem.button;
    NSWindow *owner = button.window;
    NSScreen *screen = owner.screen;
    NSScreen *primary = NSScreen.screens.firstObject;
    if (!screen || !primary) return (ProofAnchor){0, 0, false};
    NSRect buttonRect = [owner convertRectToScreen:[button convertRect:button.bounds toView:nil]];
    NSRect work = screen.visibleFrame;
    double x = MIN(MAX(NSMidX(buttonRect) - width / 2, NSMinX(work)), MAX(NSMinX(work), NSMaxX(work) - width));
    double top = MAX(MIN(NSMinY(buttonRect) - 4, NSMaxY(work)), NSMinY(work) + height);
    fprintf(stderr, "%llu anchor button=(%.1f,%.1f,%.1f,%.1f) panel=(%.1f,%.1f) scale=%.2f\n",
            clock_gettime_nsec_np(CLOCK_UPTIME_RAW), NSMinX(buttonRect), NSMinY(buttonRect),
            NSWidth(buttonRect), NSHeight(buttonRect), x, top, screen.backingScaleFactor);
    return (ProofAnchor){x - NSMinX(primary.frame), NSMaxY(primary.frame) - top, true};
}

void proof_watch_window(void *view, int role) {
    NSWindow *window = [(__bridge NSView *)view window];
    if (!window) return;
    switch (role) {
        case ProofDashboard: dashboard = window; break;
        case ProofPreferences: settings = window; break;
        case ProofViewer: viewer = window; break;
    }
    fprintf(stderr, "%llu fixture-window role=%d id=%ld\n",
            clock_gettime_nsec_np(CLOCK_UPTIME_RAW), role, (long)window.windowNumber);
    for (id observer in windowObservers[@(role)]) [NSNotificationCenter.defaultCenter removeObserver:observer];
    NSMutableArray *observers = [NSMutableArray array];
    for (NSNotificationName name in @[NSWindowDidChangeOcclusionStateNotification,
         NSWindowDidBecomeKeyNotification, NSWindowDidResignKeyNotification,
         NSWindowDidMiniaturizeNotification, NSWindowDidDeminiaturizeNotification,
         NSWindowWillCloseNotification]) {
        id observer = [NSNotificationCenter.defaultCenter addObserverForName:name object:window
            queue:NSOperationQueue.mainQueue usingBlock:^(NSNotification *note) {
                NSWindow *observed = note.object;
                if (role == ProofDashboard && [note.name isEqualToString:NSWindowDidBecomeKeyNotification]) {
                    NSRect frame = observed.frame;
                    fprintf(stderr, "%llu dashboard-key frame=(%.1f,%.1f,%.1f,%.1f) scale=%.2f active=%d\n",
                            clock_gettime_nsec_np(CLOCK_UPTIME_RAW), NSMinX(frame), NSMinY(frame),
                            NSWidth(frame), NSHeight(frame), observed.backingScaleFactor, NSApp.isActive);
                }
                scheduleDockRefresh();
            }];
        [observers addObject:observer];
    }
    windowObservers[@(role)] = observers;
    scheduleDockRefresh();
}

bool proof_dark(void) {
    return [[NSApp.effectiveAppearance bestMatchFromAppearancesWithNames:
        @[NSAppearanceNameAqua, NSAppearanceNameDarkAqua]] isEqualToString:NSAppearanceNameDarkAqua];
}

bool proof_reduce_transparency(void) {
    return NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceTransparency;
}

@interface ProofWebView : WKWebView
@property(nonatomic, copy) void (^entered)(void);
@end

@implementation ProofWebView
- (BOOL)becomeFirstResponder {
    BOOL accepted = [super becomeFirstResponder];
    if (accepted && self.entered) self.entered();
    return accepted;
}
@end

@interface ProofDocument : NSObject <WKNavigationDelegate, WKScriptMessageHandler>
@property(nonatomic) ProofWebView *web;
@property(nonatomic) WKNavigation *initialNavigation;
@property(nonatomic) int kind;
@property(nonatomic) uint64_t revision;
@property(nonatomic) ProofAction action;
@property(nonatomic) bool ready;
@property(nonatomic) bool initialAllowed;
@property(nonatomic) bool valid;
- (void)emit:(int)event start:(int)start end:(int)end first:(int)first last:(int)last;
- (void)invalidate;
- (void)focusEntry;
@end

static NSHashTable<ProofDocument *> *documents;

static bool hasWebResponder(ProofWebView *web) {
    if (!web.window || !web.window.isKeyWindow || web.isHiddenOrHasHiddenAncestor) return false;
    NSResponder *responder = web.window.firstResponder;
    return responder == web ||
        ([responder isKindOfClass:NSView.class] && [(NSView *)responder isDescendantOf:web]);
}

static bool routeDocumentTab(NSEvent *event) {
    for (ProofDocument *document in documents) {
        if (!document.valid || !document.ready || !hasWebResponder(document.web)) continue;
        bool backwards = (event.modifierFlags & NSEventModifierFlagShift) != 0;
        __weak ProofDocument *weakDocument = document;
        [document.web callAsyncJavaScript:@"return proofTabNeedsNativeExit(backwards);"
            arguments:@{@"backwards": @(backwards)} inFrame:nil inContentWorld:WKContentWorld.pageWorld completionHandler:^(id value, NSError *error) {
                ProofDocument *current = weakDocument;
                if (current.valid && hasWebResponder(current.web) && (error || [value isEqual:@YES])) {
                    if (error) proof_log("webkit-tab-script-error");
                    proof_log(backwards ? "webkit-tab-exit-backward" : "webkit-tab-exit-forward");
                    [current emit:ProofTabExit start:backwards end:0 first:0 last:0];
                }
            }];
        return true;
    }
    return false;
}

static const char *handlerNames[] = {"proofDocument", "prDiff"};

@implementation ProofDocument
- (void)emit:(int)event start:(int)start end:(int)end first:(int)first last:(int)last {
    if (self.valid && self.action) self.action(event, self.kind, self.revision, start, end, first, last);
}

- (void)invalidate {
    if (!self.valid) return;
    self.valid = false;
    [documents removeObject:self];
    self.web.entered = nil;
    self.web.navigationDelegate = nil;
    [self.web stopLoading];
    for (size_t i = 0; i < sizeof(handlerNames) / sizeof(*handlerNames); i++) {
        [self.web.configuration.userContentController removeScriptMessageHandlerForName:@(handlerNames[i])];
    }
    [self.web removeFromSuperview];
    self.web = nil;
    self.initialNavigation = nil;
    proof_log("document-detached");
}

- (void)focusEntry {
    if (!self.valid || !self.ready || !hasWebResponder(self.web)) return;
    bool sequential = sequentialEntryTime > 0 && NSProcessInfo.processInfo.systemUptime - sequentialEntryTime < 0.5;
    bool backwards = sequential && backwardEntry;
    sequentialEntryTime = 0;
    [self.web callAsyncJavaScript:@"proofFocusEntry(backwards, sequential);"
        arguments:@{@"backwards": @(backwards), @"sequential": @(sequential)}
        inFrame:nil inContentWorld:WKContentWorld.pageWorld completionHandler:nil];
}

- (void)webView:(WKWebView *)web decidePolicyForNavigationAction:(WKNavigationAction *)action
    decisionHandler:(void (^)(WKNavigationActionPolicy))decision {
    BOOL initial = self.valid && !self.initialAllowed && web == self.web &&
        action.targetFrame.isMainFrame && action.navigationType == WKNavigationTypeOther &&
        [action.request.URL.absoluteString isEqualToString:@"about:blank"];
    if (initial) self.initialAllowed = true;
    else proof_log("navigation-cancelled");
    decision(initial ? WKNavigationActionPolicyAllow : WKNavigationActionPolicyCancel);
}

- (void)webView:(WKWebView *)web didFinishNavigation:(WKNavigation *)navigation {
    if (!self.valid || web != self.web || navigation != self.initialNavigation) return;
    self.ready = true;
    [self focusEntry];
    if (self.kind != ProofFiles) return;

    NSURL *patchURL = [NSBundle.mainBundle URLForResource:@"Change" withExtension:@"patch"];
    NSString *patch = patchURL ? [NSString stringWithContentsOfURL:patchURL encoding:NSUTF8StringEncoding error:NULL] : nil;
    if (!patch) {
        [self emit:ProofDocumentError start:0 end:0 first:0 last:0];
        return;
    }
    NSDictionary *arguments = @{@"files": @[@{@"path": @"fixture.txt", @"changeType": @"MODIFIED", @"additions": @3, @"deletions": @2}],
        @"patches": @[@{@"filename": @"fixture.txt", @"patch": patch, @"sha": @"fixture-blob"}],
        @"state": @{@"collapsed": @[], @"selectedPath": @"fixture.txt", @"navigationRevision": @1, @"focus": @NO},
        @"options": @{@"style": @"unified", @"wraps": @NO, @"dark": @(proof_dark())}};
    __weak ProofDocument *weakDocument = self;
    [web callAsyncJavaScript:@"prDiff.setFiles(files, patches, true); prDiff.configure(['fixture.txt'], state, options); proofFirstUsefulDiff();"
        arguments:arguments inFrame:nil inContentWorld:WKContentWorld.pageWorld completionHandler:^(id value, NSError *error) {
            if (error) [weakDocument emit:ProofDocumentError start:0 end:0 first:0 last:0];
        }];
}

- (void)webView:(WKWebView *)web didFailNavigation:(WKNavigation *)navigation withError:(NSError *)error {
    if (web == self.web && navigation == self.initialNavigation)
        [self emit:ProofDocumentError start:0 end:0 first:0 last:0];
}

- (void)webView:(WKWebView *)web didFailProvisionalNavigation:(WKNavigation *)navigation withError:(NSError *)error {
    [self webView:web didFailNavigation:navigation withError:error];
}

- (void)webViewWebContentProcessDidTerminate:(WKWebView *)web {
    if (web == self.web) [self emit:ProofDocumentError start:0 end:0 first:0 last:0];
}

static int readSide(id side) {
    if ([side isEqual:@"deletions"]) return 1;
    if ([side isEqual:@"additions"]) return 2;
    return 0;
}

- (void)userContentController:(WKUserContentController *)controller didReceiveScriptMessage:(WKScriptMessage *)message {
    if (!self.valid || !self.ready || !message.frameInfo.isMainFrame || message.webView != self.web ||
        ![message.body isKindOfClass:NSDictionary.class]) return;
    NSDictionary *body = message.body;
    NSString *kind = body[@"kind"];
    if ([message.name isEqualToString:@"proofDocument"]) {
        int event = 0;
        if ([kind isEqual:@"focus-entered"]) {
            if (self.kind == ProofFiles) proof_log("pierre-document-focused");
            else if ([body[@"target"] isEqual:@"reply"]) proof_log("conversation-reply-focused");
            else if ([body[@"target"] isEqual:@"reference"]) proof_log("conversation-reference-focused");
        }
        if ([kind isEqual:@"reply"] && self.kind == ProofConversation) event = ProofReply;
        if ([kind isEqual:@"useful-diff"] && self.kind == ProofFiles) event = ProofUsefulDiff;
        if ([kind isEqual:@"diff-timeout"] && self.kind == ProofFiles) event = ProofDocumentError;
        if (event) [self emit:event start:0 end:0 first:0 last:0];
        return;
    }
    if (self.kind != ProofFiles || ![message.name isEqualToString:@"prDiff"]) return;
    if ([kind isEqual:@"clear-selection"]) [self emit:ProofClearSelection start:0 end:0 first:0 last:0];
    if ([kind isEqual:@"error"] || [kind isEqual:@"file-error"])
        [self emit:ProofDocumentError start:0 end:0 first:0 last:0];
    if ([kind isEqual:@"selection"] && [body[@"path"] isEqual:@"fixture.txt"] &&
        [body[@"start"] isKindOfClass:NSNumber.class] && [body[@"end"] isKindOfClass:NSNumber.class]) {
        int first = readSide(body[@"side"]);
        int last = body[@"endSide"] ? readSide(body[@"endSide"]) : first;
        [self emit:ProofSelection start:[body[@"start"] intValue] end:[body[@"end"] intValue] first:first last:last];
    }
}
@end

void *proof_make_document(int kind, uint64_t revision, ProofAction action) {
    NSCAssert(NSThread.isMainThread, @"WebKit is main-thread only");
    ProofDocument *document = [ProofDocument new];
    document.kind = kind;
    document.revision = revision;
    document.action = action;
    document.valid = true;

    WKWebViewConfiguration *config = [WKWebViewConfiguration new];
    config.websiteDataStore = WKWebsiteDataStore.nonPersistentDataStore;
    [config.userContentController addScriptMessageHandler:document name:@"proofDocument"];
    if (kind == ProofFiles) [config.userContentController addScriptMessageHandler:document name:@"prDiff"];
    if (runeDocumentTabHandoff) {
        NSURL *focusURL = [NSBundle.mainBundle URLForResource:@"DocumentFocus" withExtension:@"js"];
        NSString *script = focusURL ? [NSString stringWithContentsOfURL:focusURL encoding:NSUTF8StringEncoding error:NULL] : nil;
        if (script) {
            WKUserScript *focus = [[WKUserScript alloc] initWithSource:script
                injectionTime:WKUserScriptInjectionTimeAtDocumentEnd forMainFrameOnly:YES];
            [config.userContentController addUserScript:focus];
        }
    }
    ProofWebView *web = [[ProofWebView alloc] initWithFrame:NSZeroRect configuration:config];
    if (runeDocumentTabHandoff) {
        if (!documents) documents = NSHashTable.weakObjectsHashTable;
        [documents addObject:document];
        __weak ProofDocument *weakDocument = document;
        web.entered = ^{
            dispatch_async(dispatch_get_main_queue(), ^{ [weakDocument focusEntry]; });
        };
    }
    document.web = web;
    web.navigationDelegate = document;
    [web setAccessibilityLabel:kind == ProofConversation ? @"Pull request conversation" : @"Pull request file diffs"];
    web.underPageBackgroundColor = NSColor.textBackgroundColor;

    NSString *name = kind == ProofConversation ? @"Conversation" : @"PRDiff";
    NSURL *htmlURL = [NSBundle.mainBundle URLForResource:name withExtension:@"html"];
    NSString *html = htmlURL ? [NSString stringWithContentsOfURL:htmlURL encoding:NSUTF8StringEncoding error:NULL] : nil;
    NSString *nonce = NSUUID.UUID.UUIDString;
    if (html && kind == ProofFiles) {
        NSURL *rendererURL = [NSBundle.mainBundle URLForResource:@"PRDiff" withExtension:@"js"];
        NSURL *probeURL = [NSBundle.mainBundle URLForResource:@"PierreProbe" withExtension:@"js"];
        NSString *renderer = rendererURL ? [NSString stringWithContentsOfURL:rendererURL encoding:NSUTF8StringEncoding error:NULL] : nil;
        NSString *probe = probeURL ? [NSString stringWithContentsOfURL:probeURL encoding:NSUTF8StringEncoding error:NULL] : nil;
        html = renderer && probe ? [html stringByReplacingOccurrencesOfString:@"__SCRIPT__"
            withString:[@[renderer, probe] componentsJoinedByString:@"\n"]] : nil;
    }
    if (html) {
        html = [html stringByReplacingOccurrencesOfString:@"__NONCE__" withString:nonce];
        document.initialNavigation = [web loadHTMLString:html baseURL:nil];
    } else {
        dispatch_async(dispatch_get_main_queue(), ^{ [document emit:ProofDocumentError start:0 end:0 first:0 last:0]; });
    }
    proof_log(kind == ProofFiles ? "files-document-created" : "conversation-document-created");
    return (__bridge_retained void *)document;
}

void *proof_document_view(void *handle) {
    return (__bridge void *)((__bridge ProofDocument *)handle).web;
}

void proof_attach_document(void *handle, void *parent) {
    WKWebView *web = ((__bridge ProofDocument *)handle).web;
    NSView *host = (__bridge NSView *)parent;
    web.frame = host.bounds;
    web.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    [host addSubview:web];
}

void proof_hold_document_callback(void *handle) {
    ProofDocument *document = (__bridge ProofDocument *)handle;
    uint64_t revision = document.revision;
    int kind = document.kind;
    ProofAction action = document.action;
    // Leave one WebKit completion pending. Its immutable old revision survives invalidation.
    [document.web callAsyncJavaScript:@"await new Promise(resolve => setTimeout(resolve, 750)); return true;"
        arguments:@{} inFrame:nil inContentWorld:WKContentWorld.pageWorld completionHandler:^(id value, NSError *error) {
            dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 750 * NSEC_PER_MSEC), dispatch_get_main_queue(), ^{
                proof_log("held-document-completion");
                if (action) action(ProofDeferred, kind, revision, 0, 0, 0, 0);
            });
        }];
}

void proof_release_document(void *handle) {
    ProofDocument *document = CFBridgingRelease(handle);
    [document invalidate];
}

void proof_capture_document(void *handle) {
    ProofDocument *document = (__bridge ProofDocument *)handle;
    const char *path = getenv("GHO_PROOF_SHOTS");
    if (!path || !document.web.window) return;
    NSString *directory = @(path);
    NSString *filename = document.kind == ProofFiles ? @"pierre-document.png" : @"conversation-document.png";
    [document.web takeSnapshotWithConfiguration:nil completionHandler:^(NSImage *image, NSError *error) {
        NSData *tiff = image.TIFFRepresentation;
        NSBitmapImageRep *bitmap = tiff ? [NSBitmapImageRep imageRepWithData:tiff] : nil;
        NSData *png = [bitmap representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
        if ([png writeToFile:[directory stringByAppendingPathComponent:filename] atomically:YES]) {
            proof_log("captured-webkit-document");
        } else {
            proof_log("webkit-capture-failed");
        }
    }];
}
