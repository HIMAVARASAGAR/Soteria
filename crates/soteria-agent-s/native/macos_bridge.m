// Documented macOS AppKit / CoreGraphics / Accessibility bridge for Soteria Agent-S.
// Incorporates architectural concepts from MIT-licensed OpenComputer (AgentBrowser,
// FocusGuard, GhostMotion, ActivityOverlay) and Cua Driver (window-scoped capture,
// AXPageReader, per-PID background dispatch), using public macOS frameworks only.

#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>
#import <CoreGraphics/CoreGraphics.h>
#import <Foundation/Foundation.h>
#include <math.h>
#include <stdint.h>
#include <string.h>
#include <sys/sysctl.h>
#include <unistd.h>

extern void CGEventPostToPid(pid_t pid, CGEventRef event);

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

static BOOL pid_is_agent_browser(pid_t pid, NSString *profile_hint) {
    NSArray<NSString *> *args = process_args(pid);
    for (NSString *a in args) {
        if ([a containsString:@"--user-data-dir="]) {
            if (profile_hint && profile_hint.length > 0 && [a containsString:profile_hint]) {
                return YES;
            }
            if ([a containsString:@"Soteria/AgentBrowser"]) {
                return YES;
            }
        }
    }
    return NO;
}

static BOOL user_hid_recently_active(void) {
    CGEventType events[] = {
        kCGEventLeftMouseDown, kCGEventRightMouseDown, kCGEventKeyDown, kCGEventFlagsChanged
    };
    for (size_t i = 0; i < sizeof(events) / sizeof(events[0]); i++) {
        double age = CGEventSourceSecondsSinceLastEventType(kCGEventSourceStateHIDSystemState, events[i]);
        if (isfinite(age) && age >= 0.0 && age < 0.35) {
            return YES;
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
    usleep(60000);
    return 1;
}

int soteria_macos_frontmost_app(char *name_buf, int name_cap, char *bundle_buf, int bundle_cap) {
    @autoreleasepool {
        NSRunningApplication *front = [NSWorkspace sharedWorkspace].frontmostApplication;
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

int soteria_macos_find_window(const char *app_query,
                              int isolate_agent_browser,
                              uint32_t *out_wid,
                              int *out_pid,
                              double *out_x,
                              double *out_y,
                              double *out_w,
                              double *out_h,
                              char *title_buf,
                              int title_cap) {
    @autoreleasepool {
        if (!app_query) return -1;
        NSString *query = [[NSString stringWithUTF8String:app_query] lowercaseString];
        BOOL want_agent_browser = (isolate_agent_browser != 0) || [query containsString:@"agent-browser"];

        NSMutableSet<NSNumber *> *matching_pids = [NSMutableSet set];
        for (NSRunningApplication *app in [NSWorkspace sharedWorkspace].runningApplications) {
            if (app.terminated) continue;
            NSString *name = [(app.localizedName ?: @"") lowercaseString];
            NSString *bundle = [(app.bundleIdentifier ?: @"") lowercaseString];
            BOOL is_chrome = [bundle isEqualToString:@"com.google.chrome"] || [name containsString:@"chrome"];
            if (want_agent_browser) {
                if (is_chrome && pid_is_agent_browser(app.processIdentifier, nil)) {
                    [matching_pids addObject:@(app.processIdentifier)];
                }
            } else {
                if (is_chrome && pid_is_agent_browser(app.processIdentifier, nil)) {
                    // Never hijack agent browser unless explicitly requested.
                    continue;
                }
                if ([name containsString:query] || [bundle containsString:query]) {
                    [matching_pids addObject:@(app.processIdentifier)];
                }
            }
        }
        if (matching_pids.count == 0) return -1;

        CFArrayRef listRef = CGWindowListCopyWindowInfo(
            kCGWindowListOptionAll | kCGWindowListExcludeDesktopElements,
            kCGNullWindowID);
        NSArray<NSDictionary *> *list = (__bridge_transfer NSArray<NSDictionary *> *)listRef;
        for (NSDictionary *info in list) {
            NSNumber *pidNum = info[(id)kCGWindowOwnerPID];
            if (!pidNum || ![matching_pids containsObject:pidNum]) continue;
            int layer = [info[(id)kCGWindowLayer] intValue];
            if (layer != 0) continue;
            NSDictionary *rawBounds = info[(id)kCGWindowBounds];
            CGRect bounds = CGRectZero;
            if (!rawBounds || !CGRectMakeWithDictionaryRepresentation((__bridge CFDictionaryRef)rawBounds, &bounds)) {
                continue;
            }
            if (bounds.size.width < 80.0 || bounds.size.height < 80.0) continue;

            if (out_wid) *out_wid = (uint32_t)[info[(id)kCGWindowNumber] unsignedIntValue];
            if (out_pid) *out_pid = [pidNum intValue];
            if (out_x) *out_x = bounds.origin.x;
            if (out_y) *out_y = bounds.origin.y;
            if (out_w) *out_w = bounds.size.width;
            if (out_h) *out_h = bounds.size.height;
            copy_cstr(info[(id)kCGWindowName] ?: @"", title_buf, title_cap);
            return 0;
        }
        return -1;
    }
}

int soteria_macos_launch_agent_browser(const char *profile_dir,
                                       const char *initial_url,
                                       char *err_buf,
                                       int err_cap) {
    @autoreleasepool {
        if (!profile_dir) {
            copy_cstr(@"Missing profile directory", err_buf, err_cap);
            return -1;
        }
        NSString *profile = [NSString stringWithUTF8String:profile_dir];
        for (NSRunningApplication *app in [NSWorkspace sharedWorkspace].runningApplications) {
            if (!app.terminated &&
                [app.bundleIdentifier isEqualToString:@"com.google.Chrome"] &&
                pid_is_agent_browser(app.processIdentifier, profile)) {
                return (int)app.processIdentifier;
            }
        }

        NSFileManager *fm = [NSFileManager defaultManager];
        if (![fm fileExistsAtPath:profile]) {
            NSError *mkErr = nil;
            [fm createDirectoryAtPath:profile
                withIntermediateDirectories:YES
                                 attributes:@{NSFilePosixPermissions : @0700}
                                      error:&mkErr];
            NSString *localState = [profile stringByAppendingPathComponent:@"Local State"];
            if (![fm fileExistsAtPath:localState]) {
                NSData *stateJson = [NSJSONSerialization
                    dataWithJSONObject:@{@"profile" : @{@"info_cache" : @{@"Default" : @{@"name" : @"Soteria Agent", @"is_using_default_name" : @NO}}}}
                               options:0
                                 error:nil];
                if (stateJson) [stateJson writeToFile:localState atomically:YES];
            }
        }

        NSRunningApplication *prior = [NSWorkspace sharedWorkspace].frontmostApplication;
        pid_t prior_pid = prior ? prior.processIdentifier : 0;

        NSMutableArray<NSString *> *args = [NSMutableArray arrayWithObjects:
            @"-na", @"Google Chrome", @"-g", @"--args",
            [NSString stringWithFormat:@"--user-data-dir=%@", profile],
            @"--no-first-run",
            @"--no-default-browser-check",
            @"--disable-backgrounding-occluded-windows",
            @"--disable-renderer-backgrounding",
            @"--disable-background-timer-throttling",
            @"--force-renderer-accessibility=complete",
            nil];
        if (initial_url && strlen(initial_url) > 0) {
            [args addObject:[NSString stringWithUTF8String:initial_url]];
        }

        NSTask *task = [[NSTask alloc] init];
        task.executableURL = [NSURL fileURLWithPath:@"/usr/bin/open"];
        task.arguments = args;
        task.standardOutput = [NSFileHandle fileHandleWithNullDevice];
        task.standardError = [NSFileHandle fileHandleWithNullDevice];
        NSError *launchErr = nil;
        if (![task launchAndReturnError:&launchErr]) {
            copy_cstr(launchErr.localizedDescription ?: @"open failed", err_buf, err_cap);
            return -1;
        }
        [task waitUntilExit];
        if (task.terminationStatus != 0) {
            copy_cstr(@"Failed launching isolated Google Chrome instance", err_buf, err_cap);
            return -1;
        }

        pid_t found_pid = -1;
        for (int i = 0; i < 40; i++) {
            uint32_t wid = 0;
            int pid = 0;
            if (soteria_macos_find_window("agent-browser", 1, &wid, &pid, NULL, NULL, NULL, NULL, NULL, 0) == 0 && pid > 0) {
                found_pid = pid;
                break;
            }
            usleep(100000);
        }
        if (found_pid > 0 && prior_pid > 0 && prior_pid != found_pid) {
            restore_focus_if_stolen(prior_pid, found_pid);
        }
        if (found_pid <= 0) {
            copy_cstr(@"Launched isolated Chrome instance but no visible window appeared within 4s", err_buf, err_cap);
            return -1;
        }
        return (int)found_pid;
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
                                         CFAbsoluteTime deadline) {
    if (!el || *visited >= 1600 || *total_chars >= max_chars || CFAbsoluteTimeGetCurrent() > deadline) {
        return;
    }
    (*visited)++;

    NSString *role = ax_attr(el, kAXRoleAttribute);
    NSString *subrole = ax_attr(el, kAXSubroleAttribute);
    if ([subrole isEqualToString:(__bridge NSString *)kAXSecureTextFieldSubrole]) {
        return;
    }
    if ([role isEqualToString:@"AXMenuBar"] || [role isEqualToString:@"AXMenuBarItem"]) {
        return;
    }

    BOOL is_web = [role isEqualToString:@"AXWebArea"];
    BOOL inside_web = in_web_area || is_web;

    if (is_web) {
        NSString *urlStr = nil;
        id urlVal = ax_attr(el, kAXURLAttribute);
        if ([urlVal isKindOfClass:[NSURL class]]) {
            urlStr = [(NSURL *)urlVal absoluteString];
        } else if ([urlVal isKindOfClass:[NSString class]]) {
            urlStr = (NSString *)urlVal;
        }
        NSString *title = ax_attr(el, kAXTitleAttribute);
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
            NSString *title = ax_attr(el, kAXTitleAttribute);
            NSString *val = nil;
            id rawVal = ax_attr(el, kAXValueAttribute);
            if ([rawVal isKindOfClass:[NSString class]]) val = (NSString *)rawVal;
            NSString *desc = ax_attr(el, kAXDescriptionAttribute);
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

    id childrenObj = ax_attr(el, kAXChildrenAttribute);
    if ([childrenObj isKindOfClass:[NSArray class]]) {
        NSArray *children = (NSArray *)childrenObj;
        for (id child in children) {
            AXUIElementRef childRef = (__bridge AXUIElementRef)child;
            walk_ax_collect_web_and_text(childRef, inside_web, web_found, lines, dedup,
                                         visited, total_chars, max_chars, deadline);
            if (*total_chars >= max_chars || CFAbsoluteTimeGetCurrent() > deadline) break;
        }
    }
}

static AXUIElementRef find_web_area_recursive(AXUIElementRef el, int depth, int *visited, CFAbsoluteTime deadline) {
    if (!el || depth > 25 || *visited > 600 || CFAbsoluteTimeGetCurrent() > deadline) return NULL;
    (*visited)++;
    NSString *role = ax_attr(el, kAXRoleAttribute);
    if ([role isEqualToString:@"AXWebArea"]) {
        CFRetain(el);
        return el;
    }
    if ([role isEqualToString:@"AXMenuBar"]) return NULL;
    id childrenObj = ax_attr(el, kAXChildrenAttribute);
    if ([childrenObj isKindOfClass:[NSArray class]]) {
        for (id child in (NSArray *)childrenObj) {
            AXUIElementRef res = find_web_area_recursive((__bridge AXUIElementRef)child, depth + 1, visited, deadline);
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
        AXUIElementSetAttributeValue(root, CFSTR("AXManualAccessibility"), kCFBooleanTrue);
        AXUIElementSetAttributeValue(root, CFSTR("AXEnhancedUserInterface"), kCFBooleanTrue);

        AXUIElementRef target = ax_attr(root, kAXFocusedWindowAttribute)
            ? (__bridge AXUIElementRef)ax_attr(root, kAXFocusedWindowAttribute)
            : NULL;
        id windowsObj = ax_attr(root, kAXWindowsAttribute);
        AXUIElementRef winRef = NULL;
        if ([windowsObj isKindOfClass:[NSArray class]] && [(NSArray *)windowsObj count] > 0) {
            winRef = (__bridge AXUIElementRef)[(NSArray *)windowsObj firstObject];
        } else if (target) {
            winRef = target;
        } else {
            winRef = root;
        }

        CFAbsoluteTime deadline = CFAbsoluteTimeGetCurrent() + 1.2;
        int web_probe_visited = 0;
        AXUIElementRef webArea = find_web_area_recursive(winRef, 0, &web_probe_visited, deadline);

        NSMutableArray<NSString *> *lines = [NSMutableArray array];
        NSMutableSet<NSString *> *dedup = [NSMutableSet set];
        int visited = 0;
        int total_chars = 0;
        int budget = max_chars > 0 ? max_chars : 6000;
        if (webArea) {
            walk_ax_collect_web_and_text(webArea, YES, YES, lines, dedup, &visited, &total_chars, budget, deadline);
            CFRelease(webArea);
        } else {
            walk_ax_collect_web_and_text(winRef, NO, NO, lines, dedup, &visited, &total_chars, budget, deadline);
        }
        CFRelease(root);

        NSString *joined = [lines componentsJoinedByString:@"\n"];
        copy_cstr(joined, out_buf, out_cap);
        return lines.count > 0 ? 0 : -1;
    }
}

static BOOL try_ax_press_at(pid_t pid, double x, double y) {
    if (pid <= 0 || !AXIsProcessTrusted()) return NO;
    AXUIElementRef app = AXUIElementCreateApplication(pid);
    if (!app) return NO;
    AXUIElementSetMessagingTimeout(app, 0.8f);
    AXUIElementRef hit = NULL;
    AXError err = AXUIElementCopyElementAtPosition(app, (float)x, (float)y, &hit);
    if (err != kAXErrorSuccess || !hit) {
        CFRelease(app);
        return NO;
    }

    AXUIElementRef cur = hit;
    CFRetain(cur);
    BOOL did_act = NO;
    for (int hop = 0; hop < 4 && cur; hop++) {
        NSString *role = ax_attr(cur, kAXRoleAttribute);
        NSString *subrole = ax_attr(cur, kAXSubroleAttribute);
        if ([subrole isEqualToString:(__bridge NSString *)kAXSecureTextFieldSubrole]) {
            break;
        }
        if ([role isEqualToString:(__bridge NSString *)kAXTextFieldRole] ||
            [role isEqualToString:(__bridge NSString *)kAXTextAreaRole] ||
            [role isEqualToString:(__bridge NSString *)kAXComboBoxRole]) {
            if (ax_is_settable(cur, kAXFocusedAttribute) &&
                AXUIElementSetAttributeValue(cur, kAXFocusedAttribute, kCFBooleanTrue) == kAXErrorSuccess) {
                did_act = YES;
                break;
            }
        }
        NSArray<NSString *> *actions = ax_action_names(cur);
        if ([actions containsObject:(__bridge NSString *)kAXPressAction]) {
            AXError pErr = AXUIElementPerformAction(cur, kAXPressAction);
            if (pErr == kAXErrorSuccess) {
                did_act = YES;
                break;
            }
        }
        if (ax_is_settable(cur, kAXSelectedAttribute) &&
            AXUIElementSetAttributeValue(cur, kAXSelectedAttribute, kCFBooleanTrue) == kAXErrorSuccess) {
            did_act = YES;
            break;
        }
        if ([role isEqualToString:(__bridge NSString *)kAXWindowRole] ||
            [role isEqualToString:(__bridge NSString *)kAXApplicationRole]) {
            break;
        }
        id parentObj = ax_attr(cur, kAXParentAttribute);
        CFRelease(cur);
        if (!parentObj) {
            cur = NULL;
            break;
        }
        cur = (__bridge AXUIElementRef)parentObj;
        CFRetain(cur);
    }
    if (cur) CFRelease(cur);
    CFRelease(hit);
    CFRelease(app);
    return did_act;
}

static void post_pid_or_global_mouse(pid_t pid, double x, double y, int num_clicks, int button, BOOL to_pid) {
    CGPoint pt = CGPointMake(x, y);
    CGEventType down = kCGEventLeftMouseDown;
    CGEventType up = kCGEventLeftMouseUp;
    CGMouseButton btn = kCGMouseButtonLeft;
    if (button == 1) {
        down = kCGEventRightMouseDown;
        up = kCGEventRightMouseUp;
        btn = kCGMouseButtonRight;
    } else if (button == 2) {
        down = kCGEventOtherMouseDown;
        up = kCGEventOtherMouseUp;
        btn = kCGMouseButtonCenter;
    }
    if (!to_pid) {
        CGWarpMouseCursorPosition(pt);
    }
    int count = num_clicks > 0 ? num_clicks : 1;
    for (int c = 1; c <= count; c++) {
        CGEventRef evDown = CGEventCreateMouseEvent(NULL, down, pt, btn);
        CGEventSetIntegerValueField(evDown, kCGMouseEventClickState, c);
        if (to_pid && pid > 0) CGEventPostToPid(pid, evDown); else CGEventPost(kCGHIDEventTap, evDown);
        CFRelease(evDown);
        usleep(25000);

        CGEventRef evUp = CGEventCreateMouseEvent(NULL, up, pt, btn);
        CGEventSetIntegerValueField(evUp, kCGMouseEventClickState, c);
        if (to_pid && pid > 0) CGEventPostToPid(pid, evUp); else CGEventPost(kCGHIDEventTap, evUp);
        CFRelease(evUp);
        usleep(30000);
    }
}

int soteria_macos_click(int pid,
                        double screen_x,
                        double screen_y,
                        int num_clicks,
                        int button,
                        int allow_global,
                        char *channel_buf,
                        int channel_cap,
                        int *out_focus_restored) {
    @autoreleasepool {
        if (out_focus_restored) *out_focus_restored = 0;
        NSRunningApplication *prior = [NSWorkspace sharedWorkspace].frontmostApplication;
        pid_t prior_pid = prior ? prior.processIdentifier : 0;

        if (pid > 0 && num_clicks <= 1 && button == 0 && try_ax_press_at((pid_t)pid, screen_x, screen_y)) {
            int restored = restore_focus_if_stolen(prior_pid, (pid_t)pid);
            if (out_focus_restored) *out_focus_restored = restored;
            copy_cstr(@"AXDirect", channel_buf, channel_cap);
            return 0;
        }
        if (pid > 0) {
            post_pid_or_global_mouse((pid_t)pid, screen_x, screen_y, num_clicks, button, YES);
            usleep(60000);
            int restored = restore_focus_if_stolen(prior_pid, (pid_t)pid);
            if (out_focus_restored) *out_focus_restored = restored;
            copy_cstr(@"PidEvent", channel_buf, channel_cap);
            return 0;
        }
        if (!allow_global) {
            copy_cstr(@"BlockedBackgroundOnly", channel_buf, channel_cap);
            return -1;
        }
        post_pid_or_global_mouse(0, screen_x, screen_y, num_clicks, button, NO);
        copy_cstr(@"ForegroundHID", channel_buf, channel_cap);
        return 0;
    }
}

static void post_key_event(pid_t pid, CGKeyCode keycode, CGEventFlags flags, const UniChar *u_chars, size_t u_len, BOOL to_pid) {
    CGEventRef down = CGEventCreateKeyboardEvent(NULL, keycode, true);
    if (flags) CGEventSetFlags(down, flags);
    if (u_chars && u_len > 0) CGEventKeyboardSetUnicodeString(down, u_len, u_chars);
    if (to_pid && pid > 0) CGEventPostToPid(pid, down); else CGEventPost(kCGHIDEventTap, down);
    CFRelease(down);
    usleep(12000);

    CGEventRef up = CGEventCreateKeyboardEvent(NULL, keycode, false);
    if (flags) CGEventSetFlags(up, flags);
    if (u_chars && u_len > 0) CGEventKeyboardSetUnicodeString(up, u_len, u_chars);
    if (to_pid && pid > 0) CGEventPostToPid(pid, up); else CGEventPost(kCGHIDEventTap, up);
    CFRelease(up);
    usleep(12000);
}

int soteria_macos_type_text(int pid,
                            double opt_x,
                            double opt_y,
                            int has_xy,
                            const char *text_utf8,
                            int overwrite,
                            int enter_key,
                            int allow_global,
                            char *channel_buf,
                            int channel_cap,
                            int *out_focus_restored) {
    @autoreleasepool {
        if (out_focus_restored) *out_focus_restored = 0;
        NSRunningApplication *prior = [NSWorkspace sharedWorkspace].frontmostApplication;
        pid_t prior_pid = prior ? prior.processIdentifier : 0;
        BOOL to_pid = (pid > 0);
        if (!to_pid && !allow_global) {
            copy_cstr(@"BlockedBackgroundOnly", channel_buf, channel_cap);
            return -1;
        }

        if (has_xy) {
            char tmp_chan[64] = {0};
            int dummy = 0;
            soteria_macos_click(pid, opt_x, opt_y, 1, 0, allow_global, tmp_chan, sizeof(tmp_chan), &dummy);
            usleep(80000);
        }

        BOOL used_ax_value = NO;
        NSString *nsText = text_utf8 ? [NSString stringWithUTF8String:text_utf8] : @"";
        if (to_pid && overwrite && nsText.length > 0 && AXIsProcessTrusted()) {
            AXUIElementRef app = AXUIElementCreateApplication((pid_t)pid);
            AXUIElementRef focused = app ? (__bridge AXUIElementRef)ax_attr(app, kAXFocusedUIElementAttribute) : NULL;
            if (focused && ax_is_settable(focused, kAXValueAttribute)) {
                NSString *sub = ax_attr(focused, kAXSubroleAttribute);
                if (![sub isEqualToString:(__bridge NSString *)kAXSecureTextFieldSubrole]) {
                    if (AXUIElementSetAttributeValue(focused, kAXValueAttribute, (__bridge CFStringRef)nsText) == kAXErrorSuccess) {
                        used_ax_value = YES;
                    }
                }
            }
            if (app) CFRelease(app);
        }

        if (!used_ax_value) {
            if (overwrite) {
                post_key_event((pid_t)pid, (CGKeyCode)0 /* 'a' */, kCGEventFlagMaskCommand, NULL, 0, to_pid);
                post_key_event((pid_t)pid, (CGKeyCode)51 /* Delete */, 0, NULL, 0, to_pid);
                usleep(40000);
            }
            NSUInteger len = nsText.length;
            NSUInteger offset = 0;
            while (offset < len) {
                NSUInteger chunk = MIN((NSUInteger)16, len - offset);
                UniChar buf[16];
                [nsText getCharacters:buf range:NSMakeRange(offset, chunk)];
                post_key_event((pid_t)pid, (CGKeyCode)0, 0, buf, chunk, to_pid);
                offset += chunk;
            }
        }
        if (enter_key) {
            usleep(30000);
            post_key_event((pid_t)pid, (CGKeyCode)36 /* Return */, 0, NULL, 0, to_pid);
        }
        if (to_pid) {
            int restored = restore_focus_if_stolen(prior_pid, (pid_t)pid);
            if (out_focus_restored) *out_focus_restored = restored;
            copy_cstr(used_ax_value ? @"AXSetValue+PidReturn" : @"PidEvent", channel_buf, channel_cap);
        } else {
            copy_cstr(@"ForegroundHID", channel_buf, channel_cap);
        }
        return 0;
    }
}

int soteria_macos_key_and_scroll(int pid,
                                 int is_scroll,
                                 double x,
                                 double y,
                                 int32_t dx,
                                 int32_t dy,
                                 int32_t keycode,
                                 uint64_t cg_flags,
                                 int allow_global,
                                 char *channel_buf,
                                 int channel_cap,
                                 int *out_focus_restored) {
    @autoreleasepool {
        if (out_focus_restored) *out_focus_restored = 0;
        NSRunningApplication *prior = [NSWorkspace sharedWorkspace].frontmostApplication;
        pid_t prior_pid = prior ? prior.processIdentifier : 0;
        BOOL to_pid = (pid > 0);
        if (!to_pid && !allow_global) {
            copy_cstr(@"BlockedBackgroundOnly", channel_buf, channel_cap);
            return -1;
        }
        if (is_scroll) {
            if (!to_pid) CGWarpMouseCursorPosition(CGPointMake(x, y));
            CGEventRef ev = CGEventCreateScrollWheelEvent(NULL, kCGScrollEventUnitLine, 2, dy, dx);
            if (to_pid) CGEventPostToPid((pid_t)pid, ev); else CGEventPost(kCGHIDEventTap, ev);
            CFRelease(ev);
        } else {
            post_key_event((pid_t)pid, (CGKeyCode)keycode, (CGEventFlags)cg_flags, NULL, 0, to_pid);
        }
        if (to_pid) {
            int restored = restore_focus_if_stolen(prior_pid, (pid_t)pid);
            if (out_focus_restored) *out_focus_restored = restored;
            copy_cstr(@"PidEvent", channel_buf, channel_cap);
        } else {
            copy_cstr(@"ForegroundHID", channel_buf, channel_cap);
        }
        return 0;
    }
}

// ── Live Non-Activating HUD + Independent Quintic Ghost Cursor (--cu-hud) ───

@interface SoteriaGhostCursorView : NSView
@property (nonatomic, assign) BOOL clickPulse;
@end

@implementation SoteriaGhostCursorView
- (void)drawRect:(NSRect)dirtyRect {
    [[NSColor clearColor] setFill];
    NSRectFill(self.bounds);
    NSRect ring = NSInsetRect(self.bounds, 5.0, 5.0);
    NSBezierPath *outer = [NSBezierPath bezierPathWithOvalInRect:ring];
    [[NSColor colorWithSRGBRed:0.15 green:0.85 blue:0.95 alpha:self.clickPulse ? 0.95 : 0.72] setStroke];
    outer.lineWidth = self.clickPulse ? 3.5 : 2.2;
    [outer stroke];

    NSRect dot = NSInsetRect(self.bounds, 12.0, 12.0);
    NSBezierPath *inner = [NSBezierPath bezierPathWithOvalInRect:dot];
    [[NSColor colorWithSRGBRed:0.20 green:0.95 blue:0.88 alpha:0.95] setFill];
    [inner fill];
}
@end

@interface SoteriaHudController : NSObject
@property (nonatomic, strong) NSPanel *pillPanel;
@property (nonatomic, strong) NSPanel *ghostPanel;
@property (nonatomic, strong) NSTextField *titleLabel;
@property (nonatomic, strong) NSTextField *detailLabel;
@property (nonatomic, strong) NSImageView *previewImage;
@property (nonatomic, strong) SoteriaGhostCursorView *ghostView;
@property (nonatomic, assign) CGPoint ghostStart;
@property (nonatomic, assign) CGPoint ghostTarget;
@property (nonatomic, assign) NSTimeInterval motionStart;
@property (nonatomic, assign) NSTimeInterval motionDuration;
@property (nonatomic, strong) NSTimer *timer;
@end

@implementation SoteriaHudController
- (void)setup {
    [NSApp setActivationPolicy:NSApplicationActivationPolicyAccessory];
    NSScreen *screen = [NSScreen mainScreen];
    NSRect sf = screen ? screen.visibleFrame : NSMakeRect(0, 0, 1440, 900);

    NSRect pillRect = NSMakeRect(NSMaxX(sf) - 340.0, NSMinY(sf) + 20.0, 320.0, 118.0);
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

    NSVisualEffectView *glass = [[NSVisualEffectView alloc] initWithFrame:NSMakeRect(0, 0, 320, 118)];
    glass.material = NSVisualEffectMaterialPopover;
    glass.blendingMode = NSVisualEffectBlendingModeBehindWindow;
    glass.state = NSVisualEffectStateActive;
    glass.wantsLayer = YES;
    glass.layer.cornerRadius = 12.0;
    glass.layer.masksToBounds = YES;

    self.previewImage = [[NSImageView alloc] initWithFrame:NSMakeRect(10, 10, 128, 98)];
    self.previewImage.imageScaling = NSImageScaleProportionallyUpOrDown;
    self.previewImage.wantsLayer = YES;
    self.previewImage.layer.cornerRadius = 6.0;
    self.previewImage.layer.masksToBounds = YES;
    [glass addSubview:self.previewImage];

    self.titleLabel = [NSTextField labelWithString:@"Soteria Agent-S"];
    self.titleLabel.frame = NSMakeRect(148, 86, 162, 20);
    self.titleLabel.font = [NSFont systemFontOfSize:12 weight:NSFontWeightSemibold];
    [glass addSubview:self.titleLabel];

    self.detailLabel = [NSTextField wrappingLabelWithString:@"Starting..."];
    self.detailLabel.frame = NSMakeRect(148, 14, 162, 68);
    self.detailLabel.font = [NSFont monospacedSystemFontOfSize:10.5 weight:NSFontWeightRegular];
    self.detailLabel.textColor = [NSColor secondaryLabelColor];
    [glass addSubview:self.detailLabel];
    self.pillPanel.contentView = glass;

    self.ghostPanel = [[NSPanel alloc] initWithContentRect:NSMakeRect(0, 0, 34, 34)
                                                 styleMask:NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel
                                                   backing:NSBackingStoreBuffered
                                                     defer:NO];
    self.ghostPanel.opaque = NO;
    self.ghostPanel.backgroundColor = [NSColor clearColor];
    self.ghostPanel.ignoresMouseEvents = YES;
    self.ghostPanel.hasShadow = NO;
    self.ghostPanel.level = NSStatusWindowLevel;
    self.ghostPanel.collectionBehavior = NSWindowCollectionBehaviorCanJoinAllSpaces | NSWindowCollectionBehaviorFullScreenAuxiliary | NSWindowCollectionBehaviorIgnoresCycle;
    self.ghostView = [[SoteriaGhostCursorView alloc] initWithFrame:NSMakeRect(0, 0, 34, 34)];
    self.ghostPanel.contentView = self.ghostView;

    self.timer = [NSTimer scheduledTimerWithTimeInterval:(1.0 / 60.0)
                                                  target:self
                                                selector:@selector(tick)
                                                userInfo:nil
                                                 repeats:YES];
}

- (void)tick {
    if (!self.ghostPanel.visible) return;
    NSTimeInterval now = [NSProcessInfo processInfo].systemUptime;
    double elapsed = MAX(0.0, now - self.motionStart);
    double p = self.motionDuration > 0.0 ? MIN(1.0, elapsed / self.motionDuration) : 1.0;
    double eased = p * p * p * (p * (p * 6.0 - 15.0) + 10.0);
    double cx = self.ghostStart.x + (self.ghostTarget.x - self.ghostStart.x) * eased;
    double cy = self.ghostStart.y + (self.ghostTarget.y - self.ghostStart.y) * eased;
    // Flip top-left logical display y to Cocoa bottom-left screen origin.
    NSScreen *main = NSScreen.screens.firstObject;
    double sh = main ? main.frame.size.height : 900.0;
    [self.ghostPanel setFrameOrigin:NSMakePoint(cx - 17.0, (sh - cy) - 17.0)];
    if (elapsed > self.motionDuration + 0.35 && self.ghostView.clickPulse) {
        self.ghostView.clickPulse = NO;
        [self.ghostView setNeedsDisplay:YES];
    }
}

- (void)applyCommand:(NSDictionary *)cmd {
    NSString *type = cmd[@"type"];
    if ([type isEqualToString:@"quit"]) {
        [NSApp terminate:nil];
        return;
    }
    if ([type isEqualToString:@"hide"]) {
        [self.pillPanel orderOut:nil];
        [self.ghostPanel orderOut:nil];
        return;
    }
    NSString *title = cmd[@"title"] ?: @"Soteria Agent-S";
    NSString *detail = cmd[@"detail"] ?: @"Running";
    self.titleLabel.stringValue = title;
    self.detailLabel.stringValue = detail;
    NSString *imgPath = cmd[@"image_path"];
    if ([imgPath isKindOfClass:[NSString class]] && imgPath.length > 0) {
        NSImage *img = [[NSImage alloc] initWithContentsOfFile:imgPath];
        if (img) self.previewImage.image = img;
    }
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
        [self.ghostView setNeedsDisplay:YES];
        [self.ghostPanel orderFrontRegardless];
    }
}
@end

int soteria_macos_cu_hud_run(void) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        SoteriaHudController *ctrl = [[SoteriaHudController alloc] init];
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
