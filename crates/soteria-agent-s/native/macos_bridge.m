// Documented macOS AppKit / CoreGraphics / Accessibility bridge for Soteria Agent-S.
// Incorporates architectural concepts from MIT-licensed OpenComputer (AgentBrowser,
// FocusGuard, GhostMotion, ActivityOverlay) and Cua Driver (window-scoped capture,
// AXPageReader, per-PID background dispatch), using public macOS frameworks only.

// Soteria adds batched reading, scoped AX actions, a private WebKit panel and preview controls.
#import <AppKit/AppKit.h>
#import <WebKit/WebKit.h>
#import <ApplicationServices/ApplicationServices.h>
#import <CoreGraphics/CoreGraphics.h>
#import <Foundation/Foundation.h>
#import <ScreenCaptureKit/ScreenCaptureKit.h>
#include <math.h>
#include <signal.h>
#include <stdint.h>
#include <string.h>
#include <sys/sysctl.h>
#include <unistd.h>

extern void CGEventPostToPid(pid_t pid, CGEventRef event);

void soteria_capture_permissions(bool *screen, bool *ax, uint32_t *width, uint32_t *height) {
    *screen = CGPreflightScreenCaptureAccess();
    *ax = AXIsProcessTrusted();
    CGRect bounds = CGDisplayBounds(CGMainDisplayID());
    *width = (uint32_t)bounds.size.width;
    *height = (uint32_t)bounds.size.height;
}

static void copy_cstr(NSString *src, char *buf, int cap) {
    if (!buf || cap <= 0) return;
    if (!src) {
        buf[0] = '\0';
        return;
    }
    const char *utf8 = [src UTF8String];
    if (!utf8) {
        buf[0] = '\0';
        return;
    }
    strlcpy(buf, utf8, (size_t)cap);
}

static id ax_attr(AXUIElementRef el, CFStringRef attr) {
    if (!el) return nil;
    CFTypeRef val = NULL;
    AXError err = AXUIElementCopyAttributeValue(el, attr, &val);
    if (err != kAXErrorSuccess || !val) return nil;
    return (__bridge_transfer id)val;
}

// One cross-process message per group. Some apps implement only scalar
// reads. Missing attributes and per-item AX errors must never become values.
static NSDictionary *ax_batch(AXUIElementRef el, BOOL *useBatch, NSArray<NSString *> *keys) {
    CFArrayRef raw = NULL;
    AXError err = kAXErrorNotImplemented;
    if (*useBatch) {
        err = AXUIElementCopyMultipleAttributeValues(el, (__bridge CFArrayRef)keys, 0, &raw);
        // Limit an unsupported API probe to one per app per observation.
        if (err == kAXErrorNotImplemented) *useBatch = NO;
    }
    NSArray *items = CFBridgingRelease(raw);
    BOOL scalar = err != kAXErrorSuccess || items.count != keys.count;
    NSMutableDictionary *result = [NSMutableDictionary dictionaryWithCapacity:keys.count];
    for (NSUInteger i = 0; i < keys.count; ++i) {
        id value = scalar ? ax_attr(el, (__bridge CFStringRef)keys[i]) : items[i];
        if (!value || value == [NSNull null]) continue;
        if (CFGetTypeID((__bridge CFTypeRef)value) == AXValueGetTypeID() &&
            AXValueGetType((__bridge AXValueRef)value) == kAXValueAXErrorType) {
            continue;
        }
        result[keys[i]] = value;
    }
    return result;
}

static NSArray<NSString *> *ax_action_names(AXUIElementRef el) {
    if (!el) return @[];
    CFArrayRef names = NULL;
    if (AXUIElementCopyActionNames(el, &names) != kAXErrorSuccess || !names) {
        return @[];
    }
    return (__bridge_transfer NSArray<NSString *> *)names;
}

static BOOL ax_is_settable(AXUIElementRef el, CFStringRef attr) {
    if (!el) return NO;
    Boolean settable = false;
    if (AXUIElementIsAttributeSettable(el, attr, &settable) != kAXErrorSuccess) return NO;
    return settable ? YES : NO;
}

static BOOL ax_rect_from_values(id posObj, id sizeObj, CGRect *out) {
    if (!out || !posObj || !sizeObj ||
        CFGetTypeID((__bridge CFTypeRef)posObj) != AXValueGetTypeID() ||
        CFGetTypeID((__bridge CFTypeRef)sizeObj) != AXValueGetTypeID()) return NO;
    CGPoint pt = CGPointZero;
    CGSize sz = CGSizeZero;
    if (!AXValueGetValue((__bridge AXValueRef)posObj, kAXValueTypeCGPoint, &pt)) return NO;
    if (!AXValueGetValue((__bridge AXValueRef)sizeObj, kAXValueTypeCGSize, &sz)) return NO;
    *out = CGRectMake(pt.x, pt.y, sz.width, sz.height);
    return YES;
}

static BOOL ax_rect(AXUIElementRef el, CGRect *out) {
    return ax_rect_from_values(ax_attr(el, kAXPositionAttribute), ax_attr(el, kAXSizeAttribute), out);
}

static NSArray<NSString *> *process_args(pid_t pid) {
    int mib[3] = {CTL_KERN, KERN_PROCARGS2, pid};
    size_t size = 0;
    if (sysctl(mib, 3, NULL, &size, NULL, 0) != 0 || size <= 4 || size > 65536) {
        return @[];
    }
    NSMutableData *data = [NSMutableData dataWithLength:size];
    if (sysctl(mib, 3, data.mutableBytes, &size, NULL, 0) != 0 || size <= 4) {
        return @[];
    }
    const uint8_t *bytes = (const uint8_t *)data.bytes;
    int32_t argc = 0;
    memcpy(&argc, bytes, sizeof(int32_t));
    size_t idx = 4;
    while (idx < size && bytes[idx] != 0) idx++;
    while (idx < size && bytes[idx] == 0) idx++;
    NSMutableArray<NSString *> *out = [NSMutableArray array];
    while ((int)out.count < argc && idx < size) {
        size_t start = idx;
        while (idx < size && bytes[idx] != 0) idx++;
        NSString *arg = [[NSString alloc] initWithBytes:bytes + start
                                                 length:idx - start
                                               encoding:NSUTF8StringEncoding];
        if (arg) [out addObject:arg];
        idx++;
    }
    return out;
}

static NSString *agent_browser_profile_dir(void) {
    return [NSHomeDirectory() stringByAppendingPathComponent:@"Library/Application Support/Soteria/AgentBrowser"];
}

static BOOL pid_is_agent_browser(pid_t pid) {
    NSString *flag = [@"--user-data-dir=" stringByAppendingString:agent_browser_profile_dir()];
    for (NSString *a in process_args(pid)) {
        if ([a isEqualToString:flag] || [a containsString:@"Soteria/AgentBrowser"]) {
            return YES;
        }
    }
    return NO;
}

static BOOL pid_is_host_ancestor(pid_t target_pid) {
    if (target_pid <= 0) return NO;
    pid_t cur = getpid();
    for (int i = 0; i < 16 && cur > 1; i++) {
        if (cur == target_pid) return YES;
        struct kinfo_proc kp;
        size_t len = sizeof(kp);
        int mib[4] = {CTL_KERN, KERN_PROC, KERN_PROC_PID, cur};
        if (sysctl(mib, 4, &kp, &len, NULL, 0) != 0 || len != sizeof(kp)) break;
        pid_t ppid = kp.kp_eproc.e_ppid;
        if (ppid <= 1 || ppid == cur) break;
        if (ppid == target_pid) return YES;
        cur = ppid;
    }
    return NO;
}

static BOOL user_hid_recently_active(void) {
    // Only back off for active physical mouse clicks/drags (< 160ms).
    // Never block on recent keyboard presses (since pressing Return or ^Space triggers Wingman!).
    CGEventType events[] = {
        kCGEventLeftMouseDown, kCGEventRightMouseDown, kCGEventLeftMouseDragged
    };
    for (size_t i = 0; i < sizeof(events) / sizeof(events[0]); i++) {
        double age = CGEventSourceSecondsSinceLastEventType(kCGEventSourceStateHIDSystemState, events[i]);
        if (isfinite(age) && age >= 0.0 && age < 0.16) {
            return YES;
        }
    }
    return NO;
}

static BOOL app_is_fullscreen_frontmost(NSString **out_name) {
    NSRunningApplication *front = [NSWorkspace sharedWorkspace].frontmostApplication;
    if (!front) return NO;
    if (AXIsProcessTrusted()) {
        AXUIElementRef root = AXUIElementCreateApplication(front.processIdentifier);
        if (root) {
            AXUIElementSetMessagingTimeout(root, 0.25f);
            AXUIElementRef win = (__bridge AXUIElementRef)ax_attr(root, kAXFocusedWindowAttribute);
            if (!win) win = (__bridge AXUIElementRef)ax_attr(root, kAXMainWindowAttribute);
            if (win) {
                id fs = ax_attr(win, CFSTR("AXFullScreen"));
                if ([fs isKindOfClass:[NSNumber class]] && [fs boolValue]) {
                    if (out_name) *out_name = front.localizedName ?: (front.bundleIdentifier ?: @"app");
                    CFRelease(root);
                    return YES;
                }
            }
            CFRelease(root);
        }
    }
    return NO;
}

static int restore_focus_if_stolen(pid_t prior_pid, pid_t target_pid) {
    if (prior_pid <= 0 || prior_pid == target_pid) return 0;
    NSRunningApplication *front = [NSWorkspace sharedWorkspace].frontmostApplication;
    if (!front || front.processIdentifier == prior_pid) return 0;
    if (user_hid_recently_active()) return 0;
    NSRunningApplication *prior = [NSRunningApplication runningApplicationWithProcessIdentifier:prior_pid];
    if (!prior || prior.terminated) return 0;
    [prior activateWithOptions:0];
    usleep(50000);
    return 1;
}

static void enable_web_ax_if_needed(pid_t pid) {
    if (pid <= 0 || !AXIsProcessTrusted()) return;
    AXUIElementRef app = AXUIElementCreateApplication(pid);
    if (!app) return;
    AXUIElementSetMessagingTimeout(app, 0.4f);
    id cur = ax_attr(app, CFSTR("AXManualAccessibility"));
    if (![cur isKindOfClass:[NSNumber class]] || ![cur boolValue]) {
        AXUIElementSetAttributeValue(app, CFSTR("AXManualAccessibility"), kCFBooleanTrue);
        AXUIElementSetAttributeValue(app, CFSTR("AXEnhancedUserInterface"), kCFBooleanTrue);
    }
    CFRelease(app);
}

static BOOL get_cg_window_bounds(pid_t pid, uint32_t wid, CGRect *out_bounds) {
    if (wid == 0) return NO;
    CFArrayRef listRef = CGWindowListCopyWindowInfo(kCGWindowListOptionAll | kCGWindowListExcludeDesktopElements, kCGNullWindowID);
    NSArray<NSDictionary *> *list = (__bridge_transfer NSArray<NSDictionary *> *)listRef;
    for (NSDictionary *info in list) {
        if ([info[(id)kCGWindowNumber] unsignedIntValue] != wid) continue;
        if (pid > 0 && [info[(id)kCGWindowOwnerPID] intValue] != pid) continue;
        NSDictionary *raw = info[(id)kCGWindowBounds];
        CGRect b = CGRectZero;
        if (raw && CGRectMakeWithDictionaryRepresentation((__bridge CFDictionaryRef)raw, &b)) {
            if (out_bounds) *out_bounds = b;
            return YES;
        }
    }
    return NO;
}

static AXUIElementRef resolve_ax_window_for_cg(AXUIElementRef appRef, uint32_t wid, CGRect cg_bounds) {
    NSArray *windows = ax_attr(appRef, kAXWindowsAttribute);
    if ([windows isKindOfClass:[NSArray class]] && windows.count > 0) {
        // 1. Exact AXWindowNumber match when exposed
        for (id wObj in windows) {
            AXUIElementRef w = (__bridge AXUIElementRef)wObj;
            NSNumber *num = ax_attr(w, CFSTR("AXWindowNumber"));
            if (wid && [num isKindOfClass:[NSNumber class]] && num.unsignedIntValue == wid) {
                CFRetain(w);
                return w;
            }
        }
        // 2. Geometry match against CGWindowBounds (used by Electron / Chromium / SwiftUI windows without AXWindowNumber)
        if (cg_bounds.size.width > 1.0 && cg_bounds.size.height > 1.0) {
            for (id wObj in windows) {
                AXUIElementRef w = (__bridge AXUIElementRef)wObj;
                CGRect wb = CGRectZero;
                if (ax_rect(w, &wb) &&
                    fabs(wb.origin.x - cg_bounds.origin.x) <= 12.0 &&
                    fabs(wb.origin.y - cg_bounds.origin.y) <= 12.0 &&
                    fabs(wb.size.width - cg_bounds.size.width) <= 12.0 &&
                    fabs(wb.size.height - cg_bounds.size.height) <= 12.0) {
                    CFRetain(w);
                    return w;
                }
            }
        }
    }
    // 3. Focused or main window fallback for single-window apps
    id focused = ax_attr(appRef, kAXFocusedWindowAttribute);
    if (!focused) focused = ax_attr(appRef, kAXMainWindowAttribute);
    if (focused) {
        AXUIElementRef fw = (__bridge AXUIElementRef)focused;
        CGRect wb = CGRectZero;
        if (!ax_rect(fw, &wb) || cg_bounds.size.width <= 1.0 ||
            (fabs(wb.origin.x - cg_bounds.origin.x) <= 24.0 && fabs(wb.size.width - cg_bounds.size.width) <= 24.0)) {
            CFRetain(fw);
            return fw;
        }
    }
    if ([windows isKindOfClass:[NSArray class]] && windows.count == 1) {
        AXUIElementRef only = (__bridge AXUIElementRef)windows[0];
        CFRetain(only);
        return only;
    }
    return NULL;
}

static BOOL element_belongs_to_window(AXUIElementRef el, uint32_t target_wid, CGRect target_bounds) {
    if (!el || target_wid == 0) return NO;
    AXUIElementRef win = (__bridge AXUIElementRef)ax_attr(el, kAXWindowAttribute);
    if (!win) {
        AXUIElementRef cur = el;
        for (int i = 0; i < 40 && cur; i++) {
            NSString *role = ax_attr(cur, kAXRoleAttribute);
            if ([role isEqualToString:(__bridge NSString *)kAXWindowRole]) {
                win = cur;
                break;
            }
            cur = (__bridge AXUIElementRef)ax_attr(cur, kAXParentAttribute);
        }
    }
    if (!win) return NO;
    NSNumber *num = ax_attr(win, CFSTR("AXWindowNumber"));
    if ([num isKindOfClass:[NSNumber class]]) {
        return num.unsignedIntValue == target_wid;
    }
    CGRect wb = CGRectZero;
    if (ax_rect(win, &wb) && target_bounds.size.width > 1.0) {
        return fabs(wb.origin.x - target_bounds.origin.x) <= 6.0 &&
               fabs(wb.origin.y - target_bounds.origin.y) <= 6.0 &&
               fabs(wb.size.width - target_bounds.size.width) <= 6.0 &&
               fabs(wb.size.height - target_bounds.size.height) <= 6.0;
    }
    return NO;
}

int soteria_macos_frontmost_app(char *name_buf, int name_cap, char *bundle_buf, int bundle_cap) {
    @autoreleasepool {
        NSRunningApplication *front = [NSWorkspace sharedWorkspace].frontmostApplication;
        if (front && !front.terminated && !pid_is_host_ancestor(front.processIdentifier) &&
            ![[front.bundleIdentifier ?: @"" lowercaseString] isEqualToString:@"in.himavarasagar.soteria"]) {
            copy_cstr(front.localizedName ?: @"", name_buf, name_cap);
            copy_cstr(front.bundleIdentifier ?: @"", bundle_buf, bundle_cap);
            return (int)front.processIdentifier;
        }

        // If Soteria's floating HUD panel currently holds key focus, return the topmost visible
        // layer-0 application window right behind Wingman in front-to-back Z-order.
        CFArrayRef listRef = CGWindowListCopyWindowInfo(
            kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements,
            kCGNullWindowID
        );
        if (listRef) {
            NSArray<NSDictionary *> *list = CFBridgingRelease(listRef);
            for (NSDictionary *info in list) {
                if ([info[(id)kCGWindowLayer] intValue] != 0) continue;
                pid_t pid = (pid_t)[info[(id)kCGWindowOwnerPID] intValue];
                if (pid <= 0 || pid_is_host_ancestor(pid)) continue;
                NSDictionary *rawBounds = info[(id)kCGWindowBounds];
                CGRect b = CGRectZero;
                if (!rawBounds || !CGRectMakeWithDictionaryRepresentation((__bridge CFDictionaryRef)rawBounds, &b)) continue;
                if (b.size.width < 120.0 || b.size.height < 90.0) continue;
                NSRunningApplication *cand = [NSRunningApplication runningApplicationWithProcessIdentifier:pid];
                if (!cand || cand.terminated) continue;
                NSString *bid = cand.bundleIdentifier ?: @"";
                if ([[bid lowercaseString] isEqualToString:@"in.himavarasagar.soteria"]) continue;
                NSString *name = cand.localizedName ?: (info[(id)kCGWindowOwnerName] ?: @"");
                copy_cstr(name, name_buf, name_cap);
                copy_cstr(bid, bundle_buf, bundle_cap);
                return (int)pid;
            }
        }

        if (!front) {
            copy_cstr(@"", name_buf, name_cap);
            copy_cstr(@"", bundle_buf, bundle_cap);
            return 0;
        }
        copy_cstr(front.localizedName ?: @"", name_buf, name_cap);
        copy_cstr(front.bundleIdentifier ?: @"", bundle_buf, bundle_cap);
        return (int)front.processIdentifier;
    }
}

int soteria_macos_discover_windows(const char *app_query,
                                   int isolate_agent_browser,
                                   uint32_t window_id_filter,
                                   const char *window_title_filter,
                                   char *json_out,
                                   int json_cap) {
    @autoreleasepool {
        if (!app_query || !*app_query) {
            copy_cstr(@"{\"status\":\"invalid_query\",\"windows\":[]}", json_out, json_cap);
            return -1;
        }
        NSString *queryRaw = [NSString stringWithUTF8String:app_query];
        NSString *query = [[queryRaw stringByTrimmingCharactersInSet:[NSCharacterSet whitespaceAndNewlineCharacterSet]] lowercaseString];
        NSString *titleFilter = (window_title_filter && *window_title_filter)
            ? [[NSString stringWithUTF8String:window_title_filter] lowercaseString]
            : nil;
        BOOL want_agent_browser = (isolate_agent_browser != 0) || [query isEqualToString:@"agent-browser"];

        // Collect live running apps without relying solely on the cached NSWorkspace array,
        // which stays stale inside CLI/TUI processes that do not pump AppKit's NSRunLoop.
        NSMutableDictionary<NSNumber *, NSRunningApplication *> *liveAppsByPid = [NSMutableDictionary dictionary];
        NSMutableDictionary<NSNumber *, NSString *> *ownerNamesByPid = [NSMutableDictionary dictionary];
        CFArrayRef cgAllWins = CGWindowListCopyWindowInfo(kCGWindowListOptionAll | kCGWindowListExcludeDesktopElements, kCGNullWindowID);
        if (cgAllWins) {
            NSArray *winList = CFBridgingRelease(cgAllWins);
            for (NSDictionary *info in winList) {
                NSNumber *pidNum = info[(id)kCGWindowOwnerPID];
                if (!pidNum || pidNum.intValue <= 0) continue;
                pid_t pid = (pid_t)pidNum.intValue;
                if (kill(pid, 0) != 0) continue;
                NSString *owner = info[(id)kCGWindowOwnerName];
                if (owner.length > 0 && !ownerNamesByPid[pidNum]) {
                    ownerNamesByPid[pidNum] = owner;
                }
                if (!liveAppsByPid[pidNum]) {
                    NSRunningApplication *app = [NSRunningApplication runningApplicationWithProcessIdentifier:pid];
                    if (app && !app.terminated) {
                        liveAppsByPid[pidNum] = app;
                    }
                }
            }
        }
        for (NSRunningApplication *app in [NSWorkspace sharedWorkspace].runningApplications) {
            if (app.terminated || app.processIdentifier <= 0) continue;
            if (kill(app.processIdentifier, 0) != 0) continue;
            NSNumber *pidNum = @(app.processIdentifier);
            if (!liveAppsByPid[pidNum]) {
                liveAppsByPid[pidNum] = app;
            }
        }

        NSMutableArray<NSRunningApplication *> *regularMatches = [NSMutableArray array];
        NSMutableArray<NSRunningApplication *> *allMatches = [NSMutableArray array];

        for (NSNumber *pidNum in liveAppsByPid) {
            NSRunningApplication *app = liveAppsByPid[pidNum];
            if (app.terminated) continue;
            NSString *ownerName = [(ownerNamesByPid[pidNum] ?: @"") lowercaseString];
            NSString *name = [(app.localizedName ?: @"") lowercaseString];
            NSString *bundle = [(app.bundleIdentifier ?: @"") lowercaseString];
            BOOL is_chrome = [bundle isEqualToString:@"com.google.chrome"] || [name isEqualToString:@"google chrome"] || [ownerName isEqualToString:@"google chrome"];
            BOOL matched = NO;
            if (want_agent_browser) {
                matched = is_chrome && pid_is_agent_browser(app.processIdentifier);
            } else {
                if (is_chrome && pid_is_agent_browser(app.processIdentifier)) {
                    continue;
                }
                if ([name isEqualToString:query] || [ownerName isEqualToString:query] || [bundle isEqualToString:query]) {
                    matched = YES;
                } else if (([query isEqualToString:@"chrome"] || [query isEqualToString:@"google-chrome"] || [query isEqualToString:@"google chrome"]) && is_chrome) {
                    matched = YES;
                }
            }
            if (matched) {
                [allMatches addObject:app];
                if (app.activationPolicy == NSApplicationActivationPolicyRegular) {
                    [regularMatches addObject:app];
                }
            }
        }

        NSArray<NSRunningApplication *> *pool = regularMatches.count > 0 ? regularMatches : allMatches;
        if (pool.count == 0) {
            NSMutableArray<NSString *> *runningApps = [NSMutableArray array];
            NSMutableSet<NSString *> *seenApps = [NSMutableSet set];
            for (NSNumber *pidNum in liveAppsByPid) {
                NSRunningApplication *app = liveAppsByPid[pidNum];
                if (app.terminated || app.activationPolicy != NSApplicationActivationPolicyRegular) {
                    continue;
                }
                NSString *loc = app.localizedName ?: (ownerNamesByPid[pidNum] ?: @"");
                NSString *bid = app.bundleIdentifier ?: @"";
                if (loc.length == 0 && bid.length == 0) continue;
                NSString *entry = (loc.length > 0 && bid.length > 0)
                    ? [NSString stringWithFormat:@"%@ (%@)", loc, bid]
                    : (loc.length > 0 ? loc : bid);
                if (![seenApps containsObject:entry]) {
                    [seenApps addObject:entry];
                    [runningApps addObject:entry];
                }
            }
            [runningApps sortUsingSelector:@selector(localizedCaseInsensitiveCompare:)];
            if (runningApps.count > 20) {
                [runningApps removeObjectsInRange:NSMakeRange(20, runningApps.count - 20)];
            }
            NSDictionary *res = @{
                @"status": @"app_not_running",
                @"app": queryRaw,
                @"agent_browser": @(want_agent_browser),
                @"windows": @[],
                @"running_apps": runningApps
            };
            NSData *jd = [NSJSONSerialization dataWithJSONObject:res options:0 error:nil];
            NSString *js = jd ? [[NSString alloc] initWithData:jd encoding:NSUTF8StringEncoding] : @"{\"status\":\"app_not_running\",\"windows\":[]}";
            copy_cstr(js, json_out, json_cap);
            return 0;
        }

        NSMutableSet<NSNumber *> *matchingPids = [NSMutableSet set];
        BOOL anyHostShielded = NO;
        // Collect AX metadata per PID (only standard document windows vs utility/backing surfaces).
        NSMutableDictionary<NSNumber *, NSDictionary *> *axByWid = [NSMutableDictionary dictionary];
        NSMutableDictionary<NSNumber *, NSArray<NSDictionary *> *> *axFramesByPid = [NSMutableDictionary dictionary];

        for (NSRunningApplication *app in pool) {
            pid_t pid = app.processIdentifier;
            [matchingPids addObject:@(pid)];
            if (pid_is_host_ancestor(pid)) anyHostShielded = YES;

            if (AXIsProcessTrusted()) {
                AXUIElementRef root = AXUIElementCreateApplication(pid);
                if (root) {
                    AXUIElementSetMessagingTimeout(root, 0.35f);
                    NSArray *axWins = ax_attr(root, kAXWindowsAttribute);
                    NSMutableArray<NSDictionary *> *frameList = [NSMutableArray array];
                    if ([axWins isKindOfClass:[NSArray class]]) {
                        BOOL useBatch = YES;
                        for (id wObj in axWins) {
                            AXUIElementRef w = (__bridge AXUIElementRef)wObj;
                            NSDictionary *meta = ax_batch(w, &useBatch, @[
                                (id)kAXSubroleAttribute, (id)kAXRoleAttribute, (id)kAXTitleAttribute,
                                (id)kAXMainAttribute, (id)kAXMinimizedAttribute, @"AXWindowNumber",
                                (id)kAXPositionAttribute, (id)kAXSizeAttribute
                            ]);
                            NSString *subrole = meta[(id)kAXSubroleAttribute] ?: @"";
                            NSString *role = meta[(id)kAXRoleAttribute] ?: @"";
                            NSString *axTitle = meta[(id)kAXTitleAttribute] ?: @"";
                            BOOL isMain = [meta[(id)kAXMainAttribute] boolValue];
                            BOOL minimized = [meta[(id)kAXMinimizedAttribute] boolValue];
                            BOOL isStd = [subrole isEqualToString:(__bridge NSString *)kAXStandardWindowSubrole] ||
                                         ([role isEqualToString:(__bridge NSString *)kAXWindowRole] && subrole.length == 0);
                            NSNumber *winNum = meta[@"AXWindowNumber"];
                            CGRect b = CGRectZero;
                            BOOL hasRect = ax_rect_from_values(meta[(id)kAXPositionAttribute],
                                                                meta[(id)kAXSizeAttribute], &b);
                            NSDictionary *entry = @{
                                @"standard": @(isStd),
                                @"title": axTitle,
                                @"main": @(isMain),
                                @"minimized": @(minimized),
                                @"has_rect": @(hasRect),
                                @"x": @(b.origin.x),
                                @"y": @(b.origin.y),
                                @"w": @(b.size.width),
                                @"h": @(b.size.height)
                            };
                            if ([winNum isKindOfClass:[NSNumber class]] && winNum.unsignedIntValue > 0) {
                                axByWid[winNum] = entry;
                            }
                            if (hasRect) {
                                [frameList addObject:entry];
                            }
                        }
                    }
                    axFramesByPid[@(pid)] = frameList;
                    CFRelease(root);
                }
            }
        }

        CFArrayRef listRef = CGWindowListCopyWindowInfo(
            kCGWindowListOptionAll | kCGWindowListExcludeDesktopElements,
            kCGNullWindowID);
        NSArray<NSDictionary *> *list = (__bridge_transfer NSArray<NSDictionary *> *)listRef;

        NSMutableArray<NSDictionary *> *rawCandidates = [NSMutableArray array];
        for (NSDictionary *info in list) {
            NSNumber *pidNum = info[(id)kCGWindowOwnerPID];
            if (!pidNum || ![matchingPids containsObject:pidNum]) continue;
            if ([info[(id)kCGWindowLayer] intValue] != 0) continue;
            NSDictionary *rawBounds = info[(id)kCGWindowBounds];
            CGRect bounds = CGRectZero;
            if (!rawBounds || !CGRectMakeWithDictionaryRepresentation((__bridge CFDictionaryRef)rawBounds, &bounds)) {
                continue;
            }
            if (bounds.size.width < 80.0 || bounds.size.height < 80.0) continue;

            uint32_t wid = [info[(id)kCGWindowNumber] unsignedIntValue];
            NSString *cgTitle = info[(id)kCGWindowName] ?: @"";
            BOOL onScreen = [info[(id)kCGWindowIsOnscreen] boolValue];

            NSDictionary *axMeta = axByWid[@(wid)];
            if (!axMeta) {
                for (NSDictionary *candAx in (axFramesByPid[pidNum] ?: @[])) {
                    if ([candAx[@"has_rect"] boolValue] &&
                        fabs([candAx[@"x"] doubleValue] - bounds.origin.x) <= 4.0 &&
                        fabs([candAx[@"y"] doubleValue] - bounds.origin.y) <= 4.0 &&
                        fabs([candAx[@"w"] doubleValue] - bounds.size.width) <= 4.0 &&
                        fabs([candAx[@"h"] doubleValue] - bounds.size.height) <= 4.0) {
                        axMeta = candAx;
                        break;
                    }
                }
            }

            NSString *axTitle = axMeta[@"title"] ?: @"";
            NSString *title = cgTitle.length > 0 ? cgTitle : axTitle;
            BOOL isStdAx = axMeta ? [axMeta[@"standard"] boolValue] : NO;
            BOOL isMain = axMeta ? [axMeta[@"main"] boolValue] : NO;
            BOOL minimized = axMeta ? [axMeta[@"minimized"] boolValue] : NO;

            [rawCandidates addObject:@{
                @"window_id": @(wid),
                @"pid": pidNum,
                @"title": title ?: @"",
                @"x": @(bounds.origin.x),
                @"y": @(bounds.origin.y),
                @"width": @(bounds.size.width),
                @"height": @(bounds.size.height),
                @"on_screen": @(onScreen),
                @"standard_ax": @(isStdAx),
                @"is_main": @(isMain),
                @"minimized": @(minimized),
                @"host_app": @(pid_is_host_ancestor(pidNum.intValue))
            }];
        }

        if (rawCandidates.count == 0) {
            NSDictionary *res = @{
                @"status": @"no_windows",
                @"app": queryRaw,
                @"host_app": @(anyHostShielded),
                @"pids": [matchingPids allObjects],
                @"windows": @[]
            };
            NSData *jd = [NSJSONSerialization dataWithJSONObject:res options:0 error:nil];
            copy_cstr(jd ? [[NSString alloc] initWithData:jd encoding:NSUTF8StringEncoding] : @"{}", json_out, json_cap);
            return 0;
        }

        // Apply explicit filters or narrow away Chrome/AppKit non-standard offscreen helper surfaces.
        NSArray<NSDictionary *> *selected = rawCandidates;
        if (window_id_filter > 0) {
            selected = [rawCandidates filteredArrayUsingPredicate:[NSPredicate predicateWithBlock:^BOOL(NSDictionary *w, NSDictionary *b) {
                return [w[@"window_id"] unsignedIntValue] == window_id_filter;
            }]];
        } else if (titleFilter.length > 0) {
            selected = [rawCandidates filteredArrayUsingPredicate:[NSPredicate predicateWithBlock:^BOOL(NSDictionary *w, NSDictionary *b) {
                NSString *t = [(w[@"title"] ?: @"") lowercaseString];
                return [t containsString:titleFilter];
            }]];
        } else {
            // Tier 1: Visible (on_screen) + standard AX window (eliminates Chromium backing/compositor surfaces).
            NSArray *tier1 = [rawCandidates filteredArrayUsingPredicate:[NSPredicate predicateWithBlock:^BOOL(NSDictionary *w, NSDictionary *b) {
                return [w[@"on_screen"] boolValue] && [w[@"standard_ax"] boolValue] && ![w[@"minimized"] boolValue];
            }]];
            if (tier1.count > 0) {
                selected = tier1;
            } else {
                // Tier 2: Visible onscreen windows with an explicit title (or any onscreen when app exposes none with title).
                NSArray *tier2 = [rawCandidates filteredArrayUsingPredicate:[NSPredicate predicateWithBlock:^BOOL(NSDictionary *w, NSDictionary *b) {
                    return [w[@"on_screen"] boolValue] && [(w[@"title"] ?: @"") length] > 0;
                }]];
                if (tier2.count > 0) {
                    selected = tier2;
                } else {
                    NSArray *tier3 = [rawCandidates filteredArrayUsingPredicate:[NSPredicate predicateWithBlock:^BOOL(NSDictionary *w, NSDictionary *b) {
                        return [w[@"on_screen"] boolValue];
                    }]];
                    if (tier3.count > 0) {
                        selected = tier3;
                    } else {
                        NSArray *tier4 = [rawCandidates filteredArrayUsingPredicate:[NSPredicate predicateWithBlock:^BOOL(NSDictionary *w, NSDictionary *b) {
                            return [w[@"standard_ax"] boolValue];
                        }]];
                        if (tier4.count > 0) selected = tier4;
                    }
                }
            }
        }

        NSString *status = @"ok";
        if (selected.count == 0) {
            status = (window_id_filter > 0 || titleFilter.length > 0) ? @"filter_no_match" : @"no_windows";
            selected = rawCandidates;
        } else if (selected.count > 1) {
            status = @"ambiguous";
        }

        NSDictionary *res = @{
            @"status": status,
            @"app": queryRaw,
            @"host_app": @(anyHostShielded),
            @"windows": selected
        };
        NSData *jd = [NSJSONSerialization dataWithJSONObject:res options:0 error:nil];
        copy_cstr(jd ? [[NSString alloc] initWithData:jd encoding:NSUTF8StringEncoding] : @"{}", json_out, json_cap);
        return 0;
    }
}

int soteria_macos_launch_target(const char *app_query,
                                int isolate_agent_browser,
                                const char *optional_url,
                                char *err_buf,
                                int err_cap) {
    @autoreleasepool {
        if (!app_query || !*app_query) {
            copy_cstr(@"Missing target app name.", err_buf, err_cap);
            return -1;
        }
        NSString *query = [NSString stringWithUTF8String:app_query];
        NSString *lower = [query lowercaseString];
        BOOL want_agent_browser = (isolate_agent_browser != 0) || [lower isEqualToString:@"agent-browser"];

        NSString *fsApp = nil;
        if (app_is_fullscreen_frontmost(&fsApp)) {
            copy_cstr([NSString stringWithFormat:@"Blocked: `%@` is currently fullscreen; refusing to launch a background app window over it.", fsApp], err_buf, err_cap);
            return -1;
        }

        NSWorkspace *ws = [NSWorkspace sharedWorkspace];
        if (want_agent_browser) {
            NSString *profile = agent_browser_profile_dir();
            NSFileManager *fm = [NSFileManager defaultManager];
            if (![fm fileExistsAtPath:profile]) {
                [fm createDirectoryAtPath:profile
              withIntermediateDirectories:YES
                               attributes:@{NSFilePosixPermissions: @(0700)}
                                    error:nil];
                NSDictionary *localState = @{@"profile": @{@"info_cache": @{@"Default": @{@"name": @"Agent", @"is_using_default_name": @NO}}}};
                NSData *lsData = [NSJSONSerialization dataWithJSONObject:localState options:0 error:nil];
                if (lsData) {
                    [lsData writeToFile:[profile stringByAppendingPathComponent:@"Local State"] atomically:YES];
                }
            }
            NSURL *chromeUrl = [ws URLForApplicationWithBundleIdentifier:@"com.google.Chrome"];
            if (!chromeUrl) {
                copy_cstr(@"Google Chrome is not installed on this Mac.", err_buf, err_cap);
                return -1;
            }
            NSMutableArray<NSString *> *args = [@[
                @"-na", chromeUrl.path,
                @"-g",
                @"--args",
                [@"--user-data-dir=" stringByAppendingString:profile],
                @"--no-first-run",
                @"--no-default-browser-check",
                @"--disable-backgrounding-occluded-windows",
                @"--disable-renderer-backgrounding",
                @"--disable-background-timer-throttling",
                @"--force-renderer-accessibility=complete"
            ] mutableCopy];
            if (optional_url && *optional_url) {
                [args addObject:[NSString stringWithUTF8String:optional_url]];
            }
            NSTask *task = [[NSTask alloc] init];
            task.executableURL = [NSURL fileURLWithPath:@"/usr/bin/open"];
            task.arguments = args;
            task.standardOutput = [NSFileHandle fileHandleWithNullDevice];
            task.standardError = [NSFileHandle fileHandleWithNullDevice];
            NSError *err = nil;
            if (![task launchAndReturnError:&err]) {
                copy_cstr(err ? err.localizedDescription : @"Failed to launch AgentBrowser.", err_buf, err_cap);
                return -1;
            }
            [task waitUntilExit];
            if (task.terminationStatus != 0) {
                copy_cstr(@"open -g failed launching AgentBrowser.", err_buf, err_cap);
                return -1;
            }
            return 0;
        }

        // General non-activating app launch for arbitrary approved macOS apps
        NSMutableArray<NSString *> *args = [@[@"-g", @"-a", query] mutableCopy];
        if (optional_url && *optional_url) {
            [args addObject:[NSString stringWithUTF8String:optional_url]];
        }
        NSTask *task = [[NSTask alloc] init];
        task.executableURL = [NSURL fileURLWithPath:@"/usr/bin/open"];
        task.arguments = args;
        task.standardOutput = [NSFileHandle fileHandleWithNullDevice];
        task.standardError = [NSFileHandle fileHandleWithNullDevice];
        NSError *err = nil;
        if (![task launchAndReturnError:&err]) {
            copy_cstr(err ? err.localizedDescription : @"Failed to launch target app.", err_buf, err_cap);
            return -1;
        }
        [task waitUntilExit];
        if (task.terminationStatus != 0) {
            copy_cstr([NSString stringWithFormat:@"Could not find or open application `%@`.", query], err_buf, err_cap);
            return -1;
        }
        return 0;
    }
}

static void walk_ax_collect_web_and_text(AXUIElementRef el,
                                         BOOL in_web_area,
                                         BOOL web_found,
                                         NSMutableArray<NSString *> *lines,
                                         NSMutableSet<NSString *> *dedup,
                                         int *visited,
                                         int *total_chars,
                                         int max_chars,
                                         CFAbsoluteTime deadline, BOOL *useBatch) {
    if (!el || *visited >= 1600 || *total_chars >= max_chars || CFAbsoluteTimeGetCurrent() > deadline) {
        return;
    }
    (*visited)++;

    // Check secure-field status before requesting any text or value.
    NSDictionary *kind = ax_batch(el, useBatch, @[(id)kAXRoleAttribute, (id)kAXSubroleAttribute]);
    NSString *role = kind[(id)kAXRoleAttribute];
    NSString *subrole = kind[(id)kAXSubroleAttribute];
    if ([subrole isEqualToString:(__bridge NSString *)kAXSecureTextFieldSubrole]) {
        return;
    }
    if ([role isEqualToString:@"AXMenuBar"] || [role isEqualToString:@"AXMenuBarItem"]) {
        return;
    }

    BOOL is_web = [role isEqualToString:@"AXWebArea"];
    BOOL inside_web = in_web_area || is_web;

    NSDictionary *details = nil;
    if (is_web) {
        details = ax_batch(el, useBatch, @[(id)kAXURLAttribute, (id)kAXTitleAttribute, (id)kAXChildrenAttribute]);
        NSString *urlStr = nil;
        id urlVal = details[(id)kAXURLAttribute];
        if ([urlVal isKindOfClass:[NSURL class]]) {
            urlStr = [(NSURL *)urlVal absoluteString];
        } else if ([urlVal isKindOfClass:[NSString class]]) {
            urlStr = (NSString *)urlVal;
        }
        NSString *title = details[(id)kAXTitleAttribute];
        if (title.length > 0 || urlStr.length > 0) {
            NSString *hdr = [NSString stringWithFormat:@"[PAGE] %@ (%@)", title ?: @"", urlStr ?: @""];
            if (![dedup containsObject:hdr]) {
                [dedup addObject:hdr];
                [lines addObject:hdr];
                *total_chars += (int)hdr.length + 1;
            }
        }
    }

    if (!web_found || inside_web || [role isEqualToString:(__bridge NSString *)kAXTextFieldRole]) {
        BOOL want_text = [role isEqualToString:(__bridge NSString *)kAXStaticTextRole] ||
                         [role isEqualToString:@"AXHeading"] ||
                         [role isEqualToString:@"AXLink"] ||
                         [role isEqualToString:(__bridge NSString *)kAXButtonRole] ||
                         [role isEqualToString:(__bridge NSString *)kAXTextFieldRole] ||
                         [role isEqualToString:(__bridge NSString *)kAXTextAreaRole];
        if (want_text) {
            details = ax_batch(el, useBatch, @[(id)kAXTitleAttribute, (id)kAXValueAttribute,
                                      (id)kAXDescriptionAttribute, (id)kAXChildrenAttribute]);
            NSString *title = details[(id)kAXTitleAttribute];
            id rawVal = details[(id)kAXValueAttribute];
            NSString *val = [rawVal isKindOfClass:[NSString class]] ? rawVal : nil;
            NSString *desc = details[(id)kAXDescriptionAttribute];
            NSString *picked = (val.length > 0) ? val : (title.length > 0 ? title : desc);
            if (picked) {
                picked = [picked stringByTrimmingCharactersInSet:[NSCharacterSet whitespaceAndNewlineCharacterSet]];
                if (picked.length > 0 && ![dedup containsObject:picked]) {
                    [dedup addObject:picked];
                    NSString *formatted = [role isEqualToString:@"AXHeading"]
                        ? [NSString stringWithFormat:@"## %@", picked]
                        : ([role isEqualToString:@"AXLink"]
                            ? [NSString stringWithFormat:@"[link] %@", picked]
                            : picked);
                    [lines addObject:formatted];
                    *total_chars += (int)formatted.length + 1;
                }
            }
        }
    }

    id childrenObj = details ? details[(id)kAXChildrenAttribute] : ax_attr(el, kAXChildrenAttribute);
    if ([childrenObj isKindOfClass:[NSArray class]]) {
        NSArray *children = (NSArray *)childrenObj;
        for (id child in children) {
            AXUIElementRef childRef = (__bridge AXUIElementRef)child;
            walk_ax_collect_web_and_text(childRef, inside_web, web_found, lines, dedup,
                                         visited, total_chars, max_chars, deadline, useBatch);
            if (*total_chars >= max_chars || CFAbsoluteTimeGetCurrent() > deadline) break;
        }
    }
}

static AXUIElementRef find_web_area_recursive(AXUIElementRef el, int depth, int *visited, CFAbsoluteTime deadline, BOOL *useBatch) {
    if (!el || depth > 25 || *visited > 600 || CFAbsoluteTimeGetCurrent() > deadline) return NULL;
    (*visited)++;
    NSDictionary *node = *useBatch ? ax_batch(el, useBatch, @[(id)kAXRoleAttribute, (id)kAXChildrenAttribute]) : nil;
    NSString *role = node ? node[(id)kAXRoleAttribute] : ax_attr(el, kAXRoleAttribute);
    if ([role isEqualToString:@"AXWebArea"]) {
        CFRetain(el);
        return el;
    }
    if ([role isEqualToString:@"AXMenuBar"]) return NULL;
    id childrenObj = node ? node[(id)kAXChildrenAttribute] : ax_attr(el, kAXChildrenAttribute);
    if ([childrenObj isKindOfClass:[NSArray class]]) {
        for (id child in (NSArray *)childrenObj) {
            AXUIElementRef res = find_web_area_recursive((__bridge AXUIElementRef)child, depth + 1, visited, deadline, useBatch);
            if (res) return res;
        }
    }
    return NULL;
}

int soteria_macos_read_ax_text(int pid, uint32_t wid, int max_chars, char *out_buf, int out_cap) {
    @autoreleasepool {
        if (pid <= 0 || !AXIsProcessTrusted()) {
            copy_cstr(@"", out_buf, out_cap);
            return -1;
        }
        AXUIElementRef root = AXUIElementCreateApplication((pid_t)pid);
        if (!root) return -1;
        AXUIElementSetMessagingTimeout(root, 1.5f);

        CGRect cg_bounds = CGRectZero;
        if (!wid || !get_cg_window_bounds((pid_t)pid, wid, &cg_bounds)) {
            CFRelease(root);
            return -1;
        }
        AXUIElementRef winRef = resolve_ax_window_for_cg(root, wid, cg_bounds);
        if (!winRef) {
            CFRelease(root);
            copy_cstr(@"", out_buf, out_cap);
            return -1;
        }

        CFAbsoluteTime deadline = CFAbsoluteTimeGetCurrent() + 1.2;
        BOOL useBatch = YES;
        int web_probe_visited = 0;
        AXUIElementRef webArea = find_web_area_recursive(winRef, 0, &web_probe_visited, deadline, &useBatch);

        NSMutableArray<NSString *> *lines = [NSMutableArray array];
        NSMutableSet<NSString *> *dedup = [NSMutableSet set];
        int visited = 0;
        int total_chars = 0;
        int budget = max_chars > 0 ? max_chars : 6000;
        if (webArea) {
            walk_ax_collect_web_and_text(webArea, YES, YES, lines, dedup, &visited, &total_chars, budget, deadline, &useBatch);
            CFRelease(webArea);
        } else {
            walk_ax_collect_web_and_text(winRef, NO, NO, lines, dedup, &visited, &total_chars, budget, deadline, &useBatch);
        }
        CFRelease(winRef);
        CFRelease(root);

        NSString *joined = [lines componentsJoinedByString:@"\n"];
        copy_cstr(joined, out_buf, out_cap);
        return lines.count > 0 ? 0 : -1;
    }
}

// ── Background Target-Scoped AX + Process-Scoped CGEventPostToPid Dispatch ────

static BOOL try_ax_press_chain(AXUIElementRef el) {
    if (!el) return NO;
    AXUIElementRef cur = el;
    CFRetain(cur);
    for (int hop = 0; hop < 4 && cur; hop++) {
        NSString *subrole = ax_attr(cur, kAXSubroleAttribute);
        if ([subrole isEqualToString:(__bridge NSString *)kAXSecureTextFieldSubrole]) {
            CFRelease(cur);
            return NO;
        }
        NSString *role = ax_attr(cur, kAXRoleAttribute);
        if ([role isEqualToString:(__bridge NSString *)kAXTextFieldRole] ||
            [role isEqualToString:(__bridge NSString *)kAXTextAreaRole] ||
            [role isEqualToString:@"AXSearchField"]) {
            if (AXUIElementSetAttributeValue(cur, kAXFocusedAttribute, kCFBooleanTrue) == kAXErrorSuccess) {
                CFRelease(cur);
                return YES;
            }
        }
        NSArray<NSString *> *actions = ax_action_names(cur);
        if ([actions containsObject:(__bridge NSString *)kAXPressAction]) {
            if (AXUIElementPerformAction(cur, kAXPressAction) == kAXErrorSuccess) {
                CFRelease(cur);
                return YES;
            }
        }
        if (ax_is_settable(cur, kAXSelectedAttribute)) {
            if (AXUIElementSetAttributeValue(cur, kAXSelectedAttribute, kCFBooleanTrue) == kAXErrorSuccess) {
                CFRelease(cur);
                return YES;
            }
        }
        if ([actions containsObject:(__bridge NSString *)kAXPickAction]) {
            if (AXUIElementPerformAction(cur, kAXPickAction) == kAXErrorSuccess) {
                CFRelease(cur);
                return YES;
            }
        }
        if (hop > 0 && ([role isEqualToString:(__bridge NSString *)kAXWindowRole] ||
                        [role isEqualToString:@"AXWebArea"] ||
                        [role isEqualToString:(__bridge NSString *)kAXScrollAreaRole])) {
            break;
        }
        AXUIElementRef parent = (__bridge AXUIElementRef)ax_attr(cur, kAXParentAttribute);
        if (!parent) break;
        CFRetain(parent);
        CFRelease(cur);
        cur = parent;
    }
    if (cur) CFRelease(cur);
    return NO;
}

// Intentional Background-mode click boundary:
// Uses `kCGEventSourceStatePrivate` + `CGEventPostToPid` (without global cursor motion or
// `kCGHIDEventTap`) so synthetic Coding Chat Background clicks never hijack the user's physical
// cursor — intentionally distinct from Wingman / Drive mode's global HID tap + eased cursor glide
// in `macos/SoteriaApp/Sources/Soteria/Desktop/ClickArchitecture.swift`.
int soteria_macos_click(int pid,
                        uint32_t wid,
                        double x,
                        double y,
                        int num_clicks,
                        int button_type,
                        uint64_t hold_flags,
                        int allow_pid_event,
                        char *channel_buf,
                        int channel_cap,
                        int *out_restored) {
    @autoreleasepool {
        if (out_restored) *out_restored = 0;
        if (pid <= 0) {
            copy_cstr(@"invalid_pid", channel_buf, channel_cap);
            return -1;
        }
        if (pid_is_host_ancestor((pid_t)pid)) {
            copy_cstr(@"host_app_protected", channel_buf, channel_cap);
            return -1;
        }
        CGRect wb = CGRectZero;
        if (!get_cg_window_bounds((pid_t)pid, wid, &wb)) {
            copy_cstr(@"target_window_gone", channel_buf, channel_cap);
            return -1;
        }
        if (!CGRectContainsPoint(wb, CGPointMake(x, y))) {
            copy_cstr(@"point_outside_target_window", channel_buf, channel_cap);
            return -1;
        }

        NSRunningApplication *front = [NSWorkspace sharedWorkspace].frontmostApplication;
        pid_t prior_pid = front ? front.processIdentifier : 0;
        if (prior_pid == pid && user_hid_recently_active()) {
            copy_cstr(@"user_active_in_target", channel_buf, channel_cap);
            return -1;
        }

        // Channel 1: Semantic Accessibility hit-test & AXPress/AXSelected inside target PID + WID.
        if (AXIsProcessTrusted() && button_type == 0 && num_clicks == 1) {
            enable_web_ax_if_needed((pid_t)pid);
            AXUIElementRef appRef = AXUIElementCreateApplication((pid_t)pid);
            if (appRef) {
                AXUIElementSetMessagingTimeout(appRef, 1.0f);
                AXUIElementRef hit = NULL;
                if (AXUIElementCopyElementAtPosition(appRef, (float)x, (float)y, &hit) == kAXErrorSuccess && hit) {
                    NSString *subrole = ax_attr(hit, kAXSubroleAttribute);
                    if ([subrole isEqualToString:(__bridge NSString *)kAXSecureTextFieldSubrole]) {
                        CFRelease(hit);
                        CFRelease(appRef);
                        copy_cstr(@"secure_field_excluded", channel_buf, channel_cap);
                        return -1;
                    }
                    if (try_ax_press_chain(hit)) {
                        CFRelease(hit);
                        CFRelease(appRef);
                        if (out_restored) *out_restored = restore_focus_if_stolen(prior_pid, (pid_t)pid);
                        copy_cstr(@"AXPress", channel_buf, channel_cap);
                        return 0;
                    }
                    CFRelease(hit);
                }
                CFRelease(appRef);
            }
        }

        // Channel 2: Process-scoped CoreGraphics event to PID (NO cursor warp, NO kCGHIDEventTap).
        if (!allow_pid_event) {
            copy_cstr(@"ax_unsupported_and_pid_event_disabled", channel_buf, channel_cap);
            return -1;
        }

        CGEventSourceRef src = CGEventSourceCreate(kCGEventSourceStatePrivate);
        if (!src) {
            copy_cstr(@"cgevent_source_failed", channel_buf, channel_cap);
            return -1;
        }
        CGPoint pt = CGPointMake(x, y);
        CGMouseButton btn = kCGMouseButtonLeft;
        CGEventType evDown = kCGEventLeftMouseDown;
        CGEventType evUp = kCGEventLeftMouseUp;
        if (button_type == 1) {
            btn = kCGMouseButtonRight;
            evDown = kCGEventRightMouseDown;
            evUp = kCGEventRightMouseUp;
        } else if (button_type == 2) {
            btn = kCGMouseButtonCenter;
            evDown = kCGEventOtherMouseDown;
            evUp = kCGEventOtherMouseUp;
        }
        // Unified ClickPhysics timing & event-synthesis profile (parity with Swift ClickPhysics).
        static const useconds_t kClickHoverSettleUs = 35000;
        static const useconds_t kClickPressHoldUs = 30000;
        static const useconds_t kClickInterClickGapUs = 25000;
        static const useconds_t kClickPostSettleUs = 150000;

        int clicks = num_clicks > 0 ? MIN(num_clicks, 3) : 1;
        CGEventRef moveEv = CGEventCreateMouseEvent(src, kCGEventMouseMoved, pt, btn);
        if (moveEv) {
            CGEventSetFlags(moveEv, (CGEventFlags)hold_flags);
            CGEventPostToPid((pid_t)pid, moveEv);
            CFRelease(moveEv);
        }
        usleep(kClickHoverSettleUs);
        for (int c = 1; c <= clicks; c++) {
            int64_t evNum = (int64_t)c;
            CGEventRef dEv = CGEventCreateMouseEvent(src, evDown, pt, btn);
            CGEventRef uEv = CGEventCreateMouseEvent(src, evUp, pt, btn);
            if (dEv) {
                CGEventSetIntegerValueField(dEv, kCGMouseEventClickState, c);
                CGEventSetIntegerValueField(dEv, kCGMouseEventNumber, evNum);
                CGEventSetFlags(dEv, (CGEventFlags)hold_flags);
                CGEventPostToPid((pid_t)pid, dEv);
                CFRelease(dEv);
            }
            usleep(kClickPressHoldUs);
            if (uEv) {
                CGEventSetIntegerValueField(uEv, kCGMouseEventClickState, c);
                CGEventSetIntegerValueField(uEv, kCGMouseEventNumber, evNum);
                CGEventSetFlags(uEv, (CGEventFlags)hold_flags);
                CGEventPostToPid((pid_t)pid, uEv);
                CFRelease(uEv);
            }
            if (c < clicks) usleep(kClickInterClickGapUs);
        }
        CFRelease(src);
        usleep(kClickPostSettleUs);
        if (out_restored) *out_restored = restore_focus_if_stolen(prior_pid, (pid_t)pid);
        copy_cstr(@"PidMouse", channel_buf, channel_cap);
        return 0;
    }
}

static void post_pid_keycode(pid_t pid, CGEventSourceRef src, CGKeyCode code, CGEventFlags flags) {
    CGEventRef kd = CGEventCreateKeyboardEvent(src, code, true);
    CGEventRef ku = CGEventCreateKeyboardEvent(src, code, false);
    if (kd) {
        CGEventSetFlags(kd, flags);
        CGEventPostToPid(pid, kd);
        CFRelease(kd);
    }
    usleep(3000);
    if (ku) {
        CGEventSetFlags(ku, flags);
        CGEventPostToPid(pid, ku);
        CFRelease(ku);
    }
}

int soteria_macos_type_text(int pid,
                            uint32_t wid,
                            int has_xy,
                            double x,
                            double y,
                            const char *text_cstr,
                            int overwrite,
                            int press_enter,
                            char *channel_buf,
                            int channel_cap,
                            int *out_restored) {
    @autoreleasepool {
        if (out_restored) *out_restored = 0;
        if (pid <= 0 || !text_cstr) {
            copy_cstr(@"invalid_args", channel_buf, channel_cap);
            return -1;
        }
        if (pid_is_host_ancestor((pid_t)pid)) {
            copy_cstr(@"host_app_protected", channel_buf, channel_cap);
            return -1;
        }
        CGRect wb = CGRectZero;
        if (!get_cg_window_bounds((pid_t)pid, wid, &wb)) {
            copy_cstr(@"target_window_gone", channel_buf, channel_cap);
            return -1;
        }
        if (has_xy && !CGRectContainsPoint(wb, CGPointMake(x, y))) {
            copy_cstr(@"point_outside_target_window", channel_buf, channel_cap);
            return -1;
        }
        NSString *text = [NSString stringWithUTF8String:text_cstr] ?: @"";
        NSRunningApplication *front = [NSWorkspace sharedWorkspace].frontmostApplication;
        pid_t prior_pid = front ? front.processIdentifier : 0;
        if (prior_pid == pid && user_hid_recently_active()) {
            copy_cstr(@"user_active_in_target", channel_buf, channel_cap);
            return -1;
        }

        AXUIElementRef targetEl = NULL;
        if (AXIsProcessTrusted()) {
            enable_web_ax_if_needed((pid_t)pid);
            AXUIElementRef appRef = AXUIElementCreateApplication((pid_t)pid);
            if (appRef) {
                AXUIElementSetMessagingTimeout(appRef, 1.0f);
                if (has_xy) {
                    AXUIElementCopyElementAtPosition(appRef, (float)x, (float)y, &targetEl);
                } else {
                    id foc = ax_attr(appRef, kAXFocusedUIElementAttribute);
                    if (foc) targetEl = (AXUIElementRef)CFRetain((__bridge CFTypeRef)foc);
                }
                if (targetEl) {
                    NSString *subrole = ax_attr(targetEl, kAXSubroleAttribute);
                    if ([subrole isEqualToString:(__bridge NSString *)kAXSecureTextFieldSubrole]) {
                        CFRelease(targetEl);
                        CFRelease(appRef);
                        copy_cstr(@"secure_field_excluded", channel_buf, channel_cap);
                        return -1;
                    }
                    if (element_belongs_to_window(targetEl, wid, wb) || has_xy) {
                        AXUIElementSetAttributeValue(targetEl, kAXFocusedAttribute, kCFBooleanTrue);
                        if (ax_is_settable(targetEl, kAXValueAttribute)) {
                            NSString *finalVal = text;
                            if (!overwrite) {
                                NSString *cur = ax_attr(targetEl, kAXValueAttribute);
                                if ([cur isKindOfClass:[NSString class]]) {
                                    id rangeObj = ax_attr(targetEl, kAXSelectedTextRangeAttribute);
                                    CFRange r = CFRangeMake(0, 0);
                                    if (rangeObj && AXValueGetValue((__bridge AXValueRef)rangeObj, kAXValueTypeCFRange, &r) &&
                                        r.location >= 0 && r.length >= 0 && (NSUInteger)(r.location + r.length) <= cur.length) {
                                        finalVal = [cur stringByReplacingCharactersInRange:NSMakeRange((NSUInteger)r.location, (NSUInteger)r.length) withString:text];
                                    } else {
                                        finalVal = [cur stringByAppendingString:text];
                                    }
                                }
                            }
                            if (AXUIElementSetAttributeValue(targetEl, kAXValueAttribute, (__bridge CFStringRef)finalVal) == kAXErrorSuccess) {
                                if (press_enter) {
                                    CGEventSourceRef src = CGEventSourceCreate(kCGEventSourceStatePrivate);
                                    if (src) {
                                        usleep(12000);
                                        post_pid_keycode((pid_t)pid, src, 36, 0);
                                        CFRelease(src);
                                    }
                                }
                                CFRelease(targetEl);
                                CFRelease(appRef);
                                if (out_restored) *out_restored = restore_focus_if_stolen(prior_pid, (pid_t)pid);
                                copy_cstr(press_enter ? @"AXSetValue+PidReturn" : @"AXSetValue", channel_buf, channel_cap);
                                return 0;
                            }
                        }
                    }
                    CFRelease(targetEl);
                    targetEl = NULL;
                }
                CFRelease(appRef);
            }
        }

        // Fallback: focus target if coordinates given (via PidMouse click) then type via PidUnicode.
        CGEventSourceRef src = CGEventSourceCreate(kCGEventSourceStatePrivate);
        if (!src) {
            copy_cstr(@"cgevent_source_failed", channel_buf, channel_cap);
            return -1;
        }
        if (has_xy) {
            CGPoint pt = CGPointMake(x, y);
            // Unified ClickPhysics timing & event-synthesis profile (parity with soteria_macos_click & Swift ClickPhysics).
            CGEventRef moveEv = CGEventCreateMouseEvent(src, kCGEventMouseMoved, pt, kCGMouseButtonLeft);
            if (moveEv) { CGEventPostToPid((pid_t)pid, moveEv); CFRelease(moveEv); }
            usleep(35000);
            CGEventRef dEv = CGEventCreateMouseEvent(src, kCGEventLeftMouseDown, pt, kCGMouseButtonLeft);
            CGEventRef uEv = CGEventCreateMouseEvent(src, kCGEventLeftMouseUp, pt, kCGMouseButtonLeft);
            if (dEv) {
                CGEventSetIntegerValueField(dEv, kCGMouseEventClickState, 1);
                CGEventSetIntegerValueField(dEv, kCGMouseEventNumber, 1);
                CGEventPostToPid((pid_t)pid, dEv);
                CFRelease(dEv);
            }
            usleep(30000);
            if (uEv) {
                CGEventSetIntegerValueField(uEv, kCGMouseEventClickState, 1);
                CGEventSetIntegerValueField(uEv, kCGMouseEventNumber, 1);
                CGEventPostToPid((pid_t)pid, uEv);
                CFRelease(uEv);
            }
            usleep(150000);
        }
        if (overwrite) {
            post_pid_keycode((pid_t)pid, src, 0, kCGEventFlagMaskCommand); // Cmd+A
            usleep(12000);
            post_pid_keycode((pid_t)pid, src, 51, 0); // Delete
            usleep(12000);
        }
        for (NSUInteger i = 0; i < text.length; i++) {
            unichar ch = [text characterAtIndex:i];
            if (ch == '\n' || ch == '\r') {
                post_pid_keycode((pid_t)pid, src, 36, 0);
                continue;
            }
            if (ch == '\t') {
                post_pid_keycode((pid_t)pid, src, 48, 0);
                continue;
            }
            // Handle surrogate pairs cleanly as UTF-16 slice of 1 or 2 code units.
            NSUInteger len = 1;
            if (CFStringIsSurrogateHighCharacter(ch) && i + 1 < text.length) {
                len = 2;
            }
            UniChar buf[2];
            buf[0] = ch;
            if (len == 2) buf[1] = [text characterAtIndex:i + 1];
            CGEventRef kd = CGEventCreateKeyboardEvent(src, 0, true);
            CGEventRef ku = CGEventCreateKeyboardEvent(src, 0, false);
            if (kd) {
                CGEventKeyboardSetUnicodeString(kd, (UniCharCount)len, buf);
                CGEventPostToPid((pid_t)pid, kd);
                CFRelease(kd);
            }
            if (ku) {
                CGEventKeyboardSetUnicodeString(ku, (UniCharCount)len, buf);
                CGEventPostToPid((pid_t)pid, ku);
                CFRelease(ku);
            }
            usleep(1200);
            if (len == 2) i++;
        }
        if (press_enter) {
            usleep(15000);
            post_pid_keycode((pid_t)pid, src, 36, 0);
        }
        CFRelease(src);
        usleep(35000);
        if (out_restored) *out_restored = restore_focus_if_stolen(prior_pid, (pid_t)pid);
        copy_cstr(@"PidUnicode", channel_buf, channel_cap);
        return 0;
    }
}

int soteria_macos_key_and_scroll(int pid,
                                 uint32_t wid,
                                 int is_scroll,
                                 double x,
                                 double y,
                                 int dx,
                                 int dy,
                                 int keycode,
                                 uint64_t cg_flags,
                                 char *channel_buf,
                                 int channel_cap,
                                 int *out_restored) {
    @autoreleasepool {
        if (out_restored) *out_restored = 0;
        if (pid <= 0) {
            copy_cstr(@"invalid_pid", channel_buf, channel_cap);
            return -1;
        }
        if (pid_is_host_ancestor((pid_t)pid)) {
            copy_cstr(@"host_app_protected", channel_buf, channel_cap);
            return -1;
        }
        CGRect wb = CGRectZero;
        if (!get_cg_window_bounds((pid_t)pid, wid, &wb)) {
            copy_cstr(@"target_window_gone", channel_buf, channel_cap);
            return -1;
        }
        if (is_scroll && !CGRectContainsPoint(wb, CGPointMake(x, y))) {
            copy_cstr(@"point_outside_target_window", channel_buf, channel_cap);
            return -1;
        }

        // Refuse global OS app/window switchers (Cmd+Tab=48, Cmd+`=50) and quit (Cmd+Q=12).
        // Note: keycode 49 is Space (Cmd+Space / Spotlight), kept intentional and explicit.
        if (!is_scroll && (cg_flags & kCGEventFlagMaskCommand) &&
            (keycode == 48 || keycode == 50 || keycode == 12)) {
            copy_cstr(@"global_os_shortcut_blocked", channel_buf, channel_cap);
            return -1;
        }

        // Refuse typing keys into a focused secure field
        if (!is_scroll && AXIsProcessTrusted()) {
            AXUIElementRef appRef = AXUIElementCreateApplication((pid_t)pid);
            if (appRef) {
                AXUIElementSetMessagingTimeout(appRef, 0.35f);
                AXUIElementRef foc = (__bridge AXUIElementRef)ax_attr(appRef, kAXFocusedUIElementAttribute);
                if (foc) {
                    NSString *subrole = ax_attr(foc, kAXSubroleAttribute);
                    if ([subrole isEqualToString:(__bridge NSString *)kAXSecureTextFieldSubrole]) {
                        CFRelease(appRef);
                        copy_cstr(@"secure_field_excluded", channel_buf, channel_cap);
                        return -1;
                    }
                }
                CFRelease(appRef);
            }
        }

        NSRunningApplication *front = [NSWorkspace sharedWorkspace].frontmostApplication;
        pid_t prior_pid = front ? front.processIdentifier : 0;
        if (prior_pid == pid && user_hid_recently_active()) {
            copy_cstr(@"user_active_in_target", channel_buf, channel_cap);
            return -1;
        }

        CGEventSourceRef src = CGEventSourceCreate(kCGEventSourceStatePrivate);
        if (!src) {
            copy_cstr(@"cgevent_source_failed", channel_buf, channel_cap);
            return -1;
        }

        if (is_scroll) {
            CGEventRef moveEv = CGEventCreateMouseEvent(src, kCGEventMouseMoved, CGPointMake(x, y), kCGMouseButtonLeft);
            if (moveEv) {
                CGEventPostToPid((pid_t)pid, moveEv);
                CFRelease(moveEv);
            }
            CGEventRef sc = CGEventCreateScrollWheelEvent2(
                src, kCGScrollEventUnitLine, 2, dy, dx, 0);
            if (sc) {
                CGEventPostToPid((pid_t)pid, sc);
                CFRelease(sc);
            }
            CFRelease(src);
            usleep(25000);
            if (out_restored) *out_restored = restore_focus_if_stolen(prior_pid, (pid_t)pid);
            copy_cstr(@"PidScroll", channel_buf, channel_cap);
            return 0;
        }

        post_pid_keycode((pid_t)pid, src, (CGKeyCode)keycode, (CGEventFlags)cg_flags);
        CFRelease(src);
        usleep(30000);
        if (out_restored) *out_restored = restore_focus_if_stolen(prior_pid, (pid_t)pid);
        copy_cstr(@"PidKey", channel_buf, channel_cap);
        return 0;
    }
}

// ── Live Non-Activating HUD + Independent Soteria Ghost Cursor (--cu-hud) ───
// Panel is 132x56 pt with pointer tip hotspot at (12, 12) from top-left
// (AppKit bottom-left coordinate (12, 44)).

static const CGFloat kGhostPanelW = 132.0;
static const CGFloat kGhostPanelH = 56.0;
static const CGFloat kGhostTipX = 12.0;
static const CGFloat kGhostTipTopY = 12.0; // AppKit y = kGhostPanelH - kGhostTipTopY = 44.0

@interface SoteriaGhostCursorView : NSView
@property (nonatomic, assign) BOOL clickPulse;
@property (nonatomic, assign) double pulseProgress; // 0..1 expanding ripple
@property (nonatomic, assign) BOOL typing;
@end

@implementation SoteriaGhostCursorView
- (void)drawRect:(NSRect)dirtyRect {
    [[NSColor clearColor] setFill];
    NSRectFill(self.bounds);

    CGFloat tipX = kGhostTipX;
    CGFloat tipY = kGhostPanelH - kGhostTipTopY; // 44.0

    // 1. Expanding click ripple centered at arrow tip
    if (self.clickPulse) {
        double t = MAX(0.0, MIN(1.0, self.pulseProgress));
        double ease = 1.0 - pow(1.0 - t, 3.0);
        CGFloat r = 4.0 + 13.0 * ease;
        CGFloat alpha = (1.0 - t) * 0.85;
        NSBezierPath *ripple = [NSBezierPath bezierPathWithOvalInRect:NSMakeRect(tipX - r, tipY - r, r * 2.0, r * 2.0)];
        [[NSColor colorWithSRGBRed:0.15 green:0.95 blue:0.88 alpha:alpha] setStroke];
        ripple.lineWidth = 2.0;
        [ripple stroke];

        NSBezierPath *core = [NSBezierPath bezierPathWithOvalInRect:NSMakeRect(tipX - 3.5, tipY - 3.5, 7.0, 7.0)];
        [[NSColor colorWithSRGBRed:0.25 green:0.98 blue:0.92 alpha:alpha * 0.55] setFill];
        [core fill];
    }

    // 2. Sculpted Soteria pointer arrow (sharp tip anchored at (tipX, tipY))
    NSBezierPath *arrow = [NSBezierPath bezierPath];
    [arrow moveToPoint:NSMakePoint(tipX, tipY)];
    [arrow lineToPoint:NSMakePoint(tipX + 2.0, tipY - 21.0)];
    [arrow lineToPoint:NSMakePoint(tipX + 7.2, tipY - 15.8)];
    [arrow lineToPoint:NSMakePoint(tipX + 14.8, tipY - 15.2)];
    [arrow closePath];
    arrow.lineJoinStyle = NSLineJoinStyleRound;

    // Soft shadow for visibility on both light & dark UIs
    [NSGraphicsContext saveGraphicsState];
    NSShadow *shadow = [[NSShadow alloc] init];
    shadow.shadowColor = [NSColor colorWithSRGBRed:0.0 green:0.0 blue:0.0 alpha:0.42];
    shadow.shadowOffset = NSMakeSize(0.0, -1.5);
    shadow.shadowBlurRadius = 4.0;
    [shadow set];

    [[NSColor colorWithSRGBRed:0.05 green:0.09 blue:0.12 alpha:0.95] setFill];
    [arrow fill];
    [NSGraphicsContext restoreGraphicsState];

    NSGradient *rim = [[NSGradient alloc] initWithStartingColor:[NSColor colorWithSRGBRed:0.18 green:0.96 blue:0.88 alpha:1.0]
                                                    endingColor:[NSColor colorWithSRGBRed:0.08 green:0.70 blue:0.88 alpha:1.0]];
    CGContextRef ctx = [[NSGraphicsContext currentContext] CGContext];
    if (ctx) {
        [NSGraphicsContext saveGraphicsState];
        CGPathRef stroked = CGPathCreateCopyByStrokingPath(arrow.CGPath, NULL, 1.8, kCGLineCapRound, kCGLineJoinRound, 4.0);
        if (stroked) {
            NSBezierPath *strokePath = [NSBezierPath bezierPathWithCGPath:stroked];
            CGPathRelease(stroked);
            [rim drawInBezierPath:strokePath angle:-45.0];
        } else {
            [[NSColor colorWithSRGBRed:0.18 green:0.95 blue:0.89 alpha:0.98] setStroke];
            arrow.lineWidth = 1.8;
            [arrow stroke];
        }
        [NSGraphicsContext restoreGraphicsState];
    }

    // Tiny luminous tip dot
    NSBezierPath *tipDot = [NSBezierPath bezierPathWithOvalInRect:NSMakeRect(tipX - 1.5, tipY - 1.5, 3.0, 3.0)];
    [[NSColor colorWithSRGBRed:0.65 green:1.0 blue:0.97 alpha:0.98] setFill];
    [tipDot fill];

    // 3. Compact "Soteria" / "Typing…" badge pill trailing bottom-right
    NSString *label = self.typing ? @"Typing…" : @"Soteria";
    NSDictionary *attrs = @{
        NSFontAttributeName: [NSFont systemFontOfSize:10.5 weight:NSFontWeightSemibold],
        NSForegroundColorAttributeName: [NSColor colorWithSRGBRed:0.92 green:0.98 blue:0.99 alpha:0.98]
    };
    NSSize ts = [label sizeWithAttributes:attrs];
    CGFloat dotSpace = 11.0;
    CGFloat pillW = MIN(kGhostPanelW - 26.0, ts.width + dotSpace + 14.0);
    CGFloat pillH = 19.0;
    NSRect pillRect = NSMakeRect(tipX + 12.0, tipY - 34.0, pillW, pillH);

    [NSGraphicsContext saveGraphicsState];
    NSShadow *pillShadow = [[NSShadow alloc] init];
    pillShadow.shadowColor = [NSColor colorWithSRGBRed:0.0 green:0.0 blue:0.0 alpha:0.35];
    pillShadow.shadowOffset = NSMakeSize(0.0, -1.0);
    pillShadow.shadowBlurRadius = 3.5;
    [pillShadow set];

    NSBezierPath *pill = [NSBezierPath bezierPathWithRoundedRect:pillRect xRadius:pillH / 2.0 yRadius:pillH / 2.0];
    [[NSColor colorWithSRGBRed:0.06 green:0.10 blue:0.14 alpha:0.90] setFill];
    [pill fill];
    [NSGraphicsContext restoreGraphicsState];

    [[NSColor colorWithSRGBRed:0.16 green:0.88 blue:0.92 alpha:0.75] setStroke];
    pill.lineWidth = 1.0;
    [pill stroke];

    // Status dot inside pill
    NSRect statusDot = NSMakeRect(NSMinX(pillRect) + 7.0, NSMinY(pillRect) + (pillH - 5.5) / 2.0, 5.5, 5.5);
    NSColor *dotColor = self.typing
        ? [NSColor colorWithSRGBRed:0.35 green:0.98 blue:0.72 alpha:1.0]
        : [NSColor colorWithSRGBRed:0.18 green:0.92 blue:0.95 alpha:1.0];
    [dotColor setFill];
    [[NSBezierPath bezierPathWithOvalInRect:statusDot] fill];

    [label drawAtPoint:NSMakePoint(NSMinX(pillRect) + 16.5, NSMinY(pillRect) + (pillH - ts.height) / 2.0 + 0.5)
        withAttributes:attrs];
}
@end

@interface SoteriaPreviewReticleView : NSView
@property (nonatomic, assign) BOOL hasNormCursor;
@property (nonatomic, assign) double normX;
@property (nonatomic, assign) double normY;
@property (nonatomic, assign) BOOL clickPulse;
@end

@implementation SoteriaPreviewReticleView
- (void)drawRect:(NSRect)dirtyRect {
    if (!self.hasNormCursor) return;
    CGFloat px = (CGFloat)(MAX(0.0, MIN(1.0, self.normX)) * self.bounds.size.width);
    CGFloat py = (CGFloat)((1.0 - MAX(0.0, MIN(1.0, self.normY))) * self.bounds.size.height);
    CGFloat r = self.clickPulse ? 11.0 : 8.0;
    NSRect ringRect = NSMakeRect(px - r, py - r, r * 2.0, r * 2.0);
    NSBezierPath *ring = [NSBezierPath bezierPathWithOvalInRect:ringRect];
    [[NSColor colorWithSRGBRed:0.15 green:0.88 blue:0.98 alpha:0.95] setStroke];
    ring.lineWidth = self.clickPulse ? 2.6 : 1.8;
    [ring stroke];
    NSRect dotRect = NSMakeRect(px - 2.5, py - 2.5, 5.0, 5.0);
    NSBezierPath *dot = [NSBezierPath bezierPathWithOvalInRect:dotRect];
    [[NSColor colorWithSRGBRed:0.25 green:0.98 blue:0.90 alpha:0.98] setFill];
    [dot fill];
}
@end

// Query only the selected CG window when validating the preview. A title change
// invalidates this observation session just as it does in the provider capture path.
static BOOL preview_target_matches(pid_t pid, CGWindowID wid, NSString *title) {
    if (pid <= 0 || wid == 0) return NO;
    NSArray *infos = CFBridgingRelease(CGWindowListCopyWindowInfo(kCGWindowListOptionIncludingWindow, wid));
    NSDictionary *info = infos.firstObject;
    return [info[(id)kCGWindowNumber] unsignedIntValue] == wid &&
        [info[(id)kCGWindowOwnerPID] intValue] == pid &&
        [info[(id)kCGWindowIsOnscreen] boolValue] &&
        [(info[(id)kCGWindowName] ?: @"") isEqualToString:title];
}

#include "window_controls.inc"

static void cu_emit(NSDictionary *message) {
    NSData *json=[NSJSONSerialization dataWithJSONObject:message options:0 error:nil];
    if (json) { fwrite(json.bytes,1,json.length,stdout); fputc('\n',stdout); fflush(stdout); }
}
static void cu_reply(NSNumber *rid,id result) {
    if (rid) cu_emit(@{@"id":rid,@"result":result});
}

@interface SoteriaHudController : NSObject
@property (nonatomic,assign) BOOL paused;
@property (nonatomic,strong) NSButton *pauseButton;
- (void)setup;
- (void)applyCommand:(NSDictionary *)cmd;
- (void)installButtons:(BOOL)browser;
@property (nonatomic, strong) NSPanel *pillPanel;
@property (nonatomic, strong) NSPanel *ghostPanel;
@property (nonatomic, strong) NSTextField *titleLabel;
@property (nonatomic, strong) NSTextField *detailLabel;
@property (nonatomic, strong) NSImageView *previewImage;
@property (nonatomic, strong) SoteriaPreviewReticleView *reticleView;
@property (nonatomic, strong) SoteriaGhostCursorView *ghostView;
@property (nonatomic, assign) CGPoint ghostStart;
@property (nonatomic, assign) CGPoint ghostTarget;
@property (nonatomic, assign) NSTimeInterval motionStart;
@property (nonatomic, assign) NSTimeInterval motionDuration;
@property (nonatomic, strong) NSTimer *timer;
@property (nonatomic, assign) CGWindowID previewWindow;
@property (nonatomic, assign) pid_t previewPid;
@property (nonatomic, copy) NSString *previewTitle;
@property (nonatomic, strong) SCContentFilter *previewFilter API_AVAILABLE(macos(12.3));
@property (nonatomic, assign) BOOL fetchingFrame;
@property (nonatomic, assign) NSTimeInterval nextFrame;

@end

@implementation SoteriaHudController
- (void)pauseControl:(id)sender {
    self.paused=!self.paused;
    self.pauseButton.title=self.paused?@"Resume":@"Pause";
    self.detailLabel.stringValue=self.paused?@"Paused":@"Resumed";
    self.reticleView.hidden=NO;
    [self.ghostPanel orderOut:nil];
    cu_emit(@{@"event":self.paused?@"pause":@"resume"});
}
- (void)stopControl:(id)sender {
    self.paused=YES;
    cu_emit(@{@"event":@"stop"});
    [self.pillPanel orderOut:nil];
    [self.ghostPanel orderOut:nil];
}
- (void)takeOver:(id)sender { [self stopControl:sender]; }
- (void)installButtons:(BOOL)browser {
    NSView *parent=self.pillPanel.contentView;
    self.pillPanel.ignoresMouseEvents=NO;
    CGFloat left=browser?parent.bounds.size.width-300:8;
    NSArray *titles=@[@"Pause",@"Take over",@"Stop"];
    SEL actions[]={@selector(pauseControl:),@selector(takeOver:),@selector(stopControl:)};
    for (NSUInteger i=0;i<3;i++) {
        NSButton *button=[NSButton buttonWithTitle:titles[i] target:self action:actions[i]];
        button.frame=NSMakeRect(left+i*99,6,97,30);
        if (browser) button.autoresizingMask=NSViewMinXMargin;
        if (!i) self.pauseButton=button;
        [parent addSubview:button];
    }
    if (!browser) self.detailLabel.frame=NSMakeRect(310,8,110,26);
}
- (void)setup {
    [NSApp setActivationPolicy:NSApplicationActivationPolicyAccessory];
    NSScreen *screen = [NSScreen mainScreen];
    NSRect sf = screen ? screen.visibleFrame : NSMakeRect(0, 0, 1440, 900);

    NSRect pillRect = NSMakeRect(NSMaxX(sf) - 442.0, NSMinY(sf) + 16.0, 426.0, 304.0);
    self.pillPanel = [[NSPanel alloc] initWithContentRect:pillRect
                                                styleMask:NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel
                                                  backing:NSBackingStoreBuffered
                                                    defer:NO];
    self.pillPanel.opaque = NO;
    self.pillPanel.backgroundColor = [NSColor clearColor];
    self.pillPanel.ignoresMouseEvents = YES;
    self.pillPanel.level = NSStatusWindowLevel;
    self.pillPanel.collectionBehavior = NSWindowCollectionBehaviorCanJoinAllSpaces | NSWindowCollectionBehaviorFullScreenAuxiliary | NSWindowCollectionBehaviorIgnoresCycle;
    self.pillPanel.hasShadow = YES;

    NSVisualEffectView *glass = [[NSVisualEffectView alloc] initWithFrame:NSMakeRect(0, 0, 426, 304)];
    glass.material = NSVisualEffectMaterialPopover;
    glass.blendingMode = NSVisualEffectBlendingModeBehindWindow;
    glass.state = NSVisualEffectStateActive;
    glass.wantsLayer = YES;
    glass.layer.cornerRadius = 12.0;
    glass.layer.masksToBounds = YES;

    NSRect imgRect = NSMakeRect(8, 64, 410, 232);
    self.previewImage = [[NSImageView alloc] initWithFrame:imgRect];
    self.previewImage.imageScaling = NSImageScaleProportionallyUpOrDown;
    self.previewImage.wantsLayer = YES;
    self.previewImage.layer.cornerRadius = 6.0;
    self.previewImage.layer.masksToBounds = YES;
    [glass addSubview:self.previewImage];

    self.reticleView = [[SoteriaPreviewReticleView alloc] initWithFrame:imgRect];
    [glass addSubview:self.reticleView];

    self.titleLabel = [NSTextField labelWithString:@"Soteria Agent-S"];
    self.titleLabel.frame = NSMakeRect(12, 40, 402, 20);
    self.titleLabel.font = [NSFont systemFontOfSize:12 weight:NSFontWeightSemibold];
    [glass addSubview:self.titleLabel];

    self.detailLabel = [NSTextField wrappingLabelWithString:@"Starting..."];
    self.detailLabel.frame = NSMakeRect(12, 6, 402, 32);
    self.detailLabel.font = [NSFont monospacedSystemFontOfSize:10.5 weight:NSFontWeightRegular];
    self.detailLabel.textColor = [NSColor secondaryLabelColor];
    [glass addSubview:self.detailLabel];
    self.pillPanel.contentView = glass;

    self.ghostPanel = [[NSPanel alloc] initWithContentRect:NSMakeRect(0, 0, kGhostPanelW, kGhostPanelH)
                                                 styleMask:NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel
                                                   backing:NSBackingStoreBuffered
                                                     defer:NO];
    self.ghostPanel.opaque = NO;
    self.ghostPanel.backgroundColor = [NSColor clearColor];
    self.ghostPanel.ignoresMouseEvents = YES;
    self.ghostPanel.hasShadow = NO;
    self.ghostPanel.level = NSStatusWindowLevel;
    self.ghostPanel.collectionBehavior = NSWindowCollectionBehaviorCanJoinAllSpaces | NSWindowCollectionBehaviorFullScreenAuxiliary | NSWindowCollectionBehaviorIgnoresCycle;
    self.ghostView = [[SoteriaGhostCursorView alloc] initWithFrame:NSMakeRect(0, 0, kGhostPanelW, kGhostPanelH)];
    self.ghostPanel.contentView = self.ghostView;

    self.timer = [NSTimer scheduledTimerWithTimeInterval:(1.0 / 60.0)
                                                  target:self
                                                selector:@selector(tick)
                                                userInfo:nil
                                                 repeats:YES];
}

- (void)bindPreview:(NSDictionary *)cmd API_AVAILABLE(macos(14.2)) {
    if (self.previewWindow) return;
    self.previewWindow = [cmd[@"wid"] unsignedIntValue];
    self.previewPid = [cmd[@"pid"] intValue];
    self.previewTitle = cmd[@"window_title"] ?: @"";
    if (!preview_target_matches(self.previewPid, self.previewWindow, self.previewTitle)) return;
    [SCShareableContent getShareableContentExcludingDesktopWindows:YES onScreenWindowsOnly:YES
        completionHandler:^(SCShareableContent *content, NSError *error) {
            for (SCWindow *window in content.windows) {
                if (window.windowID == self.previewWindow && window.owningApplication.processID == self.previewPid) {
                    dispatch_async(dispatch_get_main_queue(), ^{
                        self.previewFilter = [[SCContentFilter alloc] initWithDesktopIndependentWindow:window];
                    });
                    break;
                }
            }
        }];
}

// An explicit visual approval requests a fresh frame of this one window.
// Never persist the frame or use the scaled preview as evidence.
- (void)captureFrame:(NSNumber *)rid API_AVAILABLE(macos(14.2)) {
    if (self.paused || !preview_target_matches(self.previewPid,self.previewWindow,self.previewTitle)) {
        cu_reply(rid,@{@"error":@"Window unavailable"}); return;
    }
    [SCShareableContent getShareableContentExcludingDesktopWindows:YES onScreenWindowsOnly:YES
        completionHandler:^(SCShareableContent *content,NSError *error) {
            for (SCWindow *window in content.windows) {
                if (window.windowID != self.previewWindow || window.owningApplication.processID != self.previewPid) continue;
                SCContentFilter *filter=[[SCContentFilter alloc] initWithDesktopIndependentWindow:window];
                SCStreamConfiguration *cfg=[SCStreamConfiguration new];
                CGRect bounds=filter.contentRect;
                CGFloat scale=MIN(1,1440/MAX(1,MAX(bounds.size.width,bounds.size.height)));
                cfg.width=MAX(1,bounds.size.width*scale);
                cfg.height=MAX(1,bounds.size.height*scale);
                cfg.showsCursor=NO;
                cfg.ignoreShadowsSingleWindow=YES;
                cfg.includeChildWindows=NO;
                [SCScreenshotManager captureImageWithFilter:filter configuration:cfg
                    completionHandler:^(CGImageRef frame,NSError *captureError) {
                        NSBitmapImageRep *rep=frame ? [[NSBitmapImageRep alloc] initWithCGImage:frame] : nil;
                        NSData *data=[rep representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
                        dispatch_async(dispatch_get_main_queue(), ^{
                            if (!data || data.length>4500000 || self.paused || captureError ||
                                !preview_target_matches(self.previewPid,self.previewWindow,self.previewTitle))
                                cu_reply(rid,@{@"error":@"No stable window frame"});
                            else cu_reply(rid,@{@"png":[data base64EncodedStringWithOptions:0]});
                        });
                    }];
                return;
            }
            dispatch_async(dispatch_get_main_queue(), ^{cu_reply(rid,@{@"error":@"Window unavailable for capture"});});
        }];
}

- (void)refreshPreview API_AVAILABLE(macos(14.2)) {
    NSTimeInterval now = NSProcessInfo.processInfo.systemUptime;
    if (!self.previewFilter || self.fetchingFrame || now < self.nextFrame) return;
    self.nextFrame = now + 0.25;
    if (!preview_target_matches(self.previewPid, self.previewWindow, self.previewTitle)) {
        self.previewFilter = nil;
        self.previewImage.image = nil;
        self.detailLabel.stringValue = @"Selected window changed";
        return;
    }
    CGRect bounds = self.previewFilter.contentRect;
    CGFloat scale = MIN(1, MIN(820 / MAX(1, bounds.size.width), 464 / MAX(1, bounds.size.height)));
    SCStreamConfiguration *cfg = [SCStreamConfiguration new];
    cfg.width = MAX(1, bounds.size.width * scale);
    cfg.height = MAX(1, bounds.size.height * scale);
    cfg.showsCursor = NO;
    cfg.ignoreShadowsSingleWindow = YES;
    cfg.includeChildWindows = NO;
    self.fetchingFrame = YES;
    [SCScreenshotManager captureImageWithFilter:self.previewFilter configuration:cfg
        completionHandler:^(CGImageRef frame, NSError *error) {
            NSImage *image = frame ? [[NSImage alloc] initWithCGImage:frame size:NSZeroSize] : nil;
            dispatch_async(dispatch_get_main_queue(), ^{
                self.fetchingFrame = NO;
                if (image && preview_target_matches(self.previewPid, self.previewWindow, self.previewTitle)) {
                    self.previewImage.image = image;
                } else {
                    self.previewFilter = nil;
                    self.previewImage.image = nil;
                    self.detailLabel.stringValue = @"Live preview unavailable";
                }
            });
        }];
}

- (void)tick {
    if (@available(macOS 14.2, *)) { if (!self.paused && self.pillPanel.visible) [self refreshPreview]; }
    if (!self.ghostPanel.visible) return;
    NSTimeInterval now = [NSProcessInfo processInfo].systemUptime;
    double elapsed = MAX(0.0, now - self.motionStart);
    double p = self.motionDuration > 0.0 ? MIN(1.0, elapsed / self.motionDuration) : 1.0;
    double eased = p * p * p * (p * (p * 6.0 - 15.0) + 10.0);
    double cx = self.ghostStart.x + (self.ghostTarget.x - self.ghostStart.x) * eased;
    double cy = self.ghostStart.y + (self.ghostTarget.y - self.ghostStart.y) * eased;
    NSScreen *main = NSScreen.screens.firstObject;
    double sh = main ? main.frame.size.height : 900.0;
    [self.ghostPanel setFrameOrigin:NSMakePoint(cx - kGhostTipX, (sh - cy) - (kGhostPanelH - kGhostTipTopY))];
    if (self.ghostView.clickPulse) {
        double rippleElapsed = MAX(0.0, elapsed - self.motionDuration * 0.65);
        double rp = MIN(1.0, rippleElapsed / 0.42);
        self.ghostView.pulseProgress = rp;
        if (rp >= 1.0) {
            self.ghostView.clickPulse = NO;
            self.ghostView.pulseProgress = 0.0;
        }
        [self.ghostView setNeedsDisplay:YES];
    }
    if (elapsed > self.motionDuration + 2.4) {
        double fade = MAX(0.0, 1.0 - (elapsed - (self.motionDuration + 2.4)) / 0.45);
        self.ghostPanel.alphaValue = fade;
        if (fade <= 0.0) {
            [self.ghostPanel orderOut:nil];
            self.ghostPanel.alphaValue = 1.0;
        }
    } else {
        self.ghostPanel.alphaValue = 1.0;
    }
}

- (void)applyCommand:(NSDictionary *)cmd {
    NSString *type = cmd[@"type"];
    if ([type isEqual:@"capture"]) {
        if (@available(macOS 14.2,*)) [self captureFrame:cmd[@"id"]];
        else cu_reply(cmd[@"id"],@{@"error":@"Window capture requires macOS 14.2 or later"});
        return;
    }
    if ([type isEqual:@"controls"]) {
        [self installButtons:NO];
        if (@available(macOS 14.2,*)) [self bindPreview:cmd];
        cu_reply(cmd[@"id"],@{});
    }
    if (self.paused && ![type isEqual:@"quit"]) return;
    if ([type isEqualToString:@"quit"]) {
        [NSApp terminate:nil];
        return;
    }
    if ([type isEqualToString:@"hide"]) {
        [self.pillPanel orderOut:nil];
        [self.ghostPanel orderOut:nil];
        return;
    }
    NSString *imgPath = cmd[@"image_path"];
    if (!self.previewWindow && [imgPath isKindOfClass:NSString.class]) {
        self.previewImage.image = [[NSImage alloc] initWithContentsOfFile:imgPath];
    }
    NSNumber *nx = cmd[@"norm_x"];
    NSNumber *ny = cmd[@"norm_y"];
    if ([nx isKindOfClass:[NSNumber class]] && [ny isKindOfClass:[NSNumber class]]) {
        self.reticleView.hasNormCursor = YES;
        self.reticleView.normX = nx.doubleValue;
        self.reticleView.normY = ny.doubleValue;
        self.reticleView.clickPulse = [cmd[@"click_pulse"] boolValue];
        [self.reticleView setNeedsDisplay:YES];
    } else if ([type isEqualToString:@"show"]) {
        self.reticleView.hasNormCursor = NO;
        [self.reticleView setNeedsDisplay:YES];
    }
    if ([type isEqualToString:@"frame"]) {
        if (@available(macOS 14.2, *)) { [self bindPreview:cmd]; }
        return;
    }
    NSString *title = cmd[@"title"] ?: @"Soteria Agent-S";
    NSString *detail = cmd[@"detail"] ?: @"Running";
    self.titleLabel.stringValue = title;
    self.detailLabel.stringValue = detail;
    [self.pillPanel orderFrontRegardless];

    NSNumber *cx = cmd[@"cursor_x"];
    NSNumber *cy = cmd[@"cursor_y"];
    if ([cx isKindOfClass:[NSNumber class]] && [cy isKindOfClass:[NSNumber class]]) {
        NSTimeInterval now = [NSProcessInfo processInfo].systemUptime;
        self.ghostStart = self.ghostPanel.visible ? self.ghostTarget : CGPointMake(cx.doubleValue, cy.doubleValue);
        self.ghostTarget = CGPointMake(cx.doubleValue, cy.doubleValue);
        self.motionStart = now;
        double dist = hypot(self.ghostTarget.x - self.ghostStart.x, self.ghostTarget.y - self.ghostStart.y);
        self.motionDuration = MIN(0.45, MAX(0.18, dist / 1200.0 + 0.14));
        self.ghostView.clickPulse = [cmd[@"click_pulse"] boolValue];
        self.ghostView.pulseProgress = 0.0;
        self.ghostView.typing = [cmd[@"typing"] boolValue] ||
                                [detail.lowercaseString hasPrefix:@"type"];
        self.ghostPanel.alphaValue = 1.0;
        [self.ghostView setNeedsDisplay:YES];
        [self.ghostPanel orderFrontRegardless];
    }
}
@end

#include "browser_window.inc"

static int cu_panel(NSString *script) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        SoteriaHudController *ctrl;
        if (script) {
            SoteriaWebController *browser=[SoteriaWebController new];
            browser.program=[NSString stringWithFormat:@"return await (%@\n)(request)",script];
            ctrl=browser;
        } else {
            ctrl=[SoteriaHudController new];
        }
        [ctrl setup];

        dispatch_async(dispatch_get_global_queue(DISPATCH_QUEUE_PRIORITY_DEFAULT, 0), ^{
            NSFileHandle *inHandle = [NSFileHandle fileHandleWithStandardInput];
            NSMutableData *acc = [NSMutableData data];
            while (true) {
                @autoreleasepool {
                    NSData *chunk = [inHandle availableData];
                    if (chunk.length == 0) {
                        dispatch_async(dispatch_get_main_queue(), ^{ [NSApp terminate:nil]; });
                        break;
                    }
                    [acc appendData:chunk];
                    while (true) {
                        const uint8_t *b = (const uint8_t *)acc.bytes;
                        NSInteger nl = -1;
                        for (NSUInteger i = 0; i < acc.length; i++) {
                            if (b[i] == '\n') { nl = (NSInteger)i; break; }
                        }
                        if (nl < 0) break;
                        NSData *lineData = [acc subdataWithRange:NSMakeRange(0, (NSUInteger)nl)];
                        [acc replaceBytesInRange:NSMakeRange(0, (NSUInteger)nl + 1) withBytes:NULL length:0];
                        if (lineData.length == 0) continue;
                        id obj = [NSJSONSerialization JSONObjectWithData:lineData options:0 error:nil];
                        if ([obj isKindOfClass:[NSDictionary class]]) {
                            NSDictionary *dict = (NSDictionary *)obj;
                            dispatch_async(dispatch_get_main_queue(), ^{ [ctrl applyCommand:dict]; });
                        }
                    }
                }
            }
        });

        [NSApp run];
        return 0;
    }
}

int soteria_macos_cu_hud_run(void) { return cu_panel(nil); }
int soteria_web_window(const char *js) {
    return cu_panel([NSString stringWithUTF8String:js]);
}
