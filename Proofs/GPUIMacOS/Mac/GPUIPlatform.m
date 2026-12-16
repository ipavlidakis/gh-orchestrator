#import <AppKit/AppKit.h>
#import <Metal/Metal.h>
#import <QuartzCore/CAMetalLayer.h>
#import <time.h>
#import "ProofPlatform.h"

void gpui_proof_defer(ProofAction action, int event, int kind, uint64_t revision,
                     int start, int end, int first, int last) {
    dispatch_async(dispatch_get_main_queue(), ^{
        action(event, kind, revision, start, end, first, last);
    });
}

void gpui_proof_prepare(void) {
    const char *appearance = getenv("GHO_PROOF_APPEARANCE");
    if (appearance && strcmp(appearance, "light") == 0) NSApp.appearance = [NSAppearance appearanceNamed:NSAppearanceNameAqua];
    if (appearance && strcmp(appearance, "dark") == 0) NSApp.appearance = [NSAppearance appearanceNamed:NSAppearanceNameDarkAqua];
    [NSApp setActivationPolicy:NSApplicationActivationPolicyAccessory];
}

void gpui_proof_watch(void *view, int role) {
    NSWindow *window = [(__bridge NSView *)view window];
    window.tabbingMode = NSWindowTabbingModeDisallowed;
    if (role == ProofDashboard && [window isKindOfClass:NSPanel.class]) {
        NSPanel *panel = (NSPanel *)window;
        [panel setContentSize:NSMakeSize(440., 152.)];
        panel.title = @"Toolkit dashboard";
        panel.titleVisibility = NSWindowTitleHidden;
        panel.titlebarAppearsTransparent = YES;
        [panel standardWindowButton:NSWindowCloseButton].hidden = YES;
        panel.becomesKeyOnlyIfNeeded = NO;
        panel.hidesOnDeactivate = NO;
        panel.movable = NO;
        panel.collectionBehavior = NSWindowCollectionBehaviorMoveToActiveSpace | NSWindowCollectionBehaviorFullScreenAuxiliary;
    } else if (role == ProofPreferences) {
        [window setContentSize:NSMakeSize(820., 620.)];
    } else if (role == ProofViewer) {
        [window setContentSize:NSMakeSize(960., 640.)];
    }
    proof_watch_window(view, role);
}

bool gpui_proof_visible(void *view) {
    return [(__bridge NSView *)view window].isVisible;
}

bool gpui_proof_show_dashboard(void *view) {
    NSWindow *window = [(__bridge NSView *)view window];
    ProofAnchor anchor = proof_dashboard_anchor(440., 152.);
    NSScreen *primary = NSScreen.screens.firstObject;
    if (!anchor.valid || !primary) return false;
    [window setFrameTopLeftPoint:NSMakePoint(NSMinX(primary.frame) + anchor.x, NSMaxY(primary.frame) - anchor.y)];
    [window makeKeyAndOrderFront:nil];
    return window.isKeyWindow;
}

bool gpui_proof_hide_dashboard(void *view) {
    NSWindow *window = [(__bridge NSView *)view window];
    if (!window.isVisible) return false;
    [window orderOut:nil];
    return true;
}

void gpui_proof_show_window(void *view) {
    NSWindow *window = [(__bridge NSView *)view window];
    if (!window.isVisible) {
        [window center];
        [window orderFront:nil];
    }
    if (NSApp.activationPolicy != NSApplicationActivationPolicyRegular) {
        [NSApp setActivationPolicy:NSApplicationActivationPolicyRegular];
        proof_log("dock-show");
    }
    [NSApp activate];
    [window makeKeyAndOrderFront:nil];
    // Switching out of accessory mode can complete after the first key request.
    __weak NSWindow *pending = window;
    dispatch_async(dispatch_get_main_queue(), ^{
        NSWindow *visible = pending;
        if (visible.isVisible && !visible.isKeyWindow) [visible makeKeyAndOrderFront:nil];
    });
}

static CAMetalLayer *metalLayer(CALayer *layer) {
    if ([layer isKindOfClass:CAMetalLayer.class]) return (CAMetalLayer *)layer;
    for (CALayer *child in layer.sublayers) {
        CAMetalLayer *metal = metalLayer(child);
        if (metal) return metal;
    }
    return nil;
}

void gpui_proof_report_metal(void *view, int role) {
    CAMetalLayer *layer = metalLayer([(__bridge NSView *)view layer]);
    if (!layer.device) return;
    fprintf(stderr, "%llu gpui-metal-layer role=%d device=%s drawable=%.0fx%.0f\n",
            clock_gettime_nsec_np(CLOCK_UPTIME_RAW), role, layer.device.name.UTF8String,
            layer.drawableSize.width, layer.drawableSize.height);
}

void gpui_proof_focus_document(void *view) {
    NSView *document = (__bridge NSView *)view;
    [document.window makeFirstResponder:document];
}

void *gpui_proof_make_editor(const char *draft) {
    NSScrollView *scroll = [NSScrollView new];
    scroll.hasVerticalScroller = YES;
    scroll.borderType = NSBezelBorder;
    NSTextView *text = [[NSTextView alloc] initWithFrame:scroll.contentView.bounds];
    text.minSize = NSMakeSize(0., 168.);
    text.maxSize = NSMakeSize(CGFLOAT_MAX, CGFLOAT_MAX);
    text.verticallyResizable = YES;
    text.autoresizingMask = NSViewWidthSizable;
    text.textContainer.widthTracksTextView = YES;
    text.textContainerInset = NSMakeSize(6., 6.);
    text.richText = NO;
    text.importsGraphics = NO;
    text.automaticLinkDetectionEnabled = NO;
    text.font = [NSFont systemFontOfSize:13.];
    text.string = @(draft);
    text.accessibilityLabel = @"Review comment";
    scroll.documentView = text;
    return (__bridge_retained void *)scroll;
}

size_t gpui_proof_read_editor(void *editor, char *bytes, size_t capacity) {
    NSScrollView *scroll = (__bridge NSScrollView *)editor;
    NSData *utf8 = [((NSTextView *)scroll.documentView).string dataUsingEncoding:NSUTF8StringEncoding];
    if (utf8.length <= capacity && utf8.length > 0) memcpy(bytes, utf8.bytes, utf8.length);
    return utf8.length;
}

void gpui_proof_focus_editor(void *editor) {
    NSScrollView *scroll = (__bridge NSScrollView *)editor;
    [scroll.window makeFirstResponder:scroll.documentView];
}

void gpui_proof_release_editor(void *editor) {
    CFBridgingRelease(editor);
}
