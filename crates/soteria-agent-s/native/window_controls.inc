// Soteria window controls. Included in macos_bridge.m so observation and
// dispatch use exactly the same public AX and CG window identity checks.
static NSString *cu_text(id value) {
    if (![value isKindOfClass:NSString.class]) return @"";
    NSString *s = [value stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet];
    return s.length <= 160 ? s : [s substringWithRange:[s rangeOfComposedCharacterSequencesForRange:NSMakeRange(0,160)]];
}

static BOOL cu_window_onscreen(pid_t pid, CGWindowID wid, CGRect *out_bounds) {
    if (pid <= 0 || wid == 0) return NO;
    NSArray *infos = CFBridgingRelease(CGWindowListCopyWindowInfo(kCGWindowListOptionIncludingWindow, wid));
    NSDictionary *info = infos.firstObject;
    if (!info) return NO;
    if ([info[(id)kCGWindowNumber] unsignedIntValue] != wid ||
        [info[(id)kCGWindowOwnerPID] intValue] != pid ||
        ![info[(id)kCGWindowIsOnscreen] boolValue]) {
        return NO;
    }
    if (out_bounds) {
        NSDictionary *raw = info[(id)kCGWindowBounds];
        CGRect b = CGRectZero;
        if (!raw || !CGRectMakeWithDictionaryRepresentation((__bridge CFDictionaryRef)raw, &b)) {
            return NO;
        }
        *out_bounds = b;
    }
    return YES;
}

static BOOL cu_app_matches(NSRunningApplication *app, pid_t pid, CGWindowID wid, id expectedObj) {
    if (!app || app.terminated) return NO;
    if (![expectedObj isKindOfClass:NSString.class]) return YES;
    NSString *expected = [[(NSString *)expectedObj stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet] lowercaseString];
    if (!expected.length || [expected isEqualToString:@"frontmost"] || [expected isEqualToString:@"desktop"]) return YES;
    NSString *bid = [(app.bundleIdentifier ?: @"") lowercaseString];
    NSString *loc = [(app.localizedName ?: @"") lowercaseString];
    if ((bid.length && [bid isEqualToString:expected]) ||
        (loc.length && [loc isEqualToString:expected]) ||
        (bid.length && [bid containsString:expected]) ||
        (loc.length && [loc containsString:expected])) {
        return YES;
    }
    NSArray *infos = CFBridgingRelease(CGWindowListCopyWindowInfo(kCGWindowListOptionIncludingWindow, wid));
    NSString *owner = [(infos.firstObject[(id)kCGWindowOwnerName] ?: @"") lowercaseString];
    return owner.length > 0 && ([owner isEqualToString:expected] || [owner containsString:expected]);
}

static NSDictionary *cu_element(AXUIElementRef el, CGRect window, BOOL *batch, NSArray **children) {
    NSDictionary *kind = ax_batch(el, batch, @[(id)kAXRoleAttribute,(id)kAXSubroleAttribute]);
    NSString *role = cu_text(kind[(id)kAXRoleAttribute]);
    if (!role.length || [role isEqual:@"AXMenuBar"] ||
        [kind[(id)kAXSubroleAttribute] isEqual:(id)kAXSecureTextFieldSubrole]) return nil;
    id list = ax_attr(el, kAXChildrenAttribute);
    if ([list isKindOfClass:NSArray.class]) *children = list;
    BOOL text = [role isEqual:@"AXTextField"] || [role isEqual:@"AXTextArea"] ||
                [role isEqual:@"AXSearchField"] || [role isEqual:@"AXComboBox"];
    BOOL scroll = [role isEqual:@"AXScrollArea"] || [role isEqual:@"AXScrollBar"] ||
                  [role isEqual:@"AXWebArea"];
    BOOL button = [@[@"AXButton",@"AXLink",@"AXRadioButton",@"AXCheckBox",@"AXPopUpButton",
                     @"AXDisclosureTriangle",@"AXTab",@"AXMenuItem",@"AXMenuButton",
                     @"AXToolbarButton",@"AXCell",@"AXRow",@"AXColorWell",@"AXIncrementor"] containsObject:role];
    BOOL passive = [@[@"AXHeading",@"AXStaticText",@"AXImage",@"AXGroup"] containsObject:role];
    if (!text && !scroll && !button && !passive) return nil;

    NSDictionary *info = ax_batch(el,batch,@[(id)kAXTitleAttribute,(id)kAXDescriptionAttribute,
        (id)kAXEnabledAttribute,(id)kAXPositionAttribute,(id)kAXSizeAttribute,(id)kAXIdentifierAttribute,
        @"AXPlaceholderValue",(id)kAXHelpAttribute]);
    CGRect rect = CGRectZero;
    if (!ax_rect_from_values(info[(id)kAXPositionAttribute],info[(id)kAXSizeAttribute],&rect)) return nil;
    rect = CGRectIntersection(window,rect);
    if (CGRectIsEmpty(rect) || rect.size.width < 2 || rect.size.height < 2) return nil;

    id enabledObj = info[(id)kAXEnabledAttribute];
    BOOL enabled = enabledObj ? [enabledObj boolValue] : YES;
    NSString *label = cu_text(info[(id)kAXTitleAttribute]);
    if (!label.length) label = cu_text(info[(id)kAXDescriptionAttribute]);
    if (!label.length) label = cu_text(info[@"AXPlaceholderValue"]);
    if (!label.length) label = cu_text(info[(id)kAXHelpAttribute]);
    if (!label.length && !text) label = cu_text(ax_attr(el,kAXValueAttribute));

    NSArray *names = enabled ? ax_action_names(el) : @[];
    BOOL pressable = [names containsObject:(id)kAXPressAction] || [names containsObject:(id)kAXPickAction];
    if ([role isEqual:@"AXGroup"] && !pressable) return nil;

    NSMutableArray *actions = [NSMutableArray array];
    id rawFieldValue = text ? ax_attr(el,kAXValueAttribute) : nil;
    NSString *fieldValue = [rawFieldValue isKindOfClass:NSString.class] ? cu_text(rawFieldValue) : (text ? @"" : nil);

    if ((button || pressable) && enabled) [actions addObject:@"click"];
    if (text && enabled) {
        [actions addObject:@"type"];
        [actions addObject:@"click"];
    }
    if (text && ([names containsObject:@"AXConfirm"] || [names containsObject:@"AXCancel"])) [actions addObject:@"press"];
    if (scroll) [actions addObject:@"scroll"];

    id check = nil;
    if ([role isEqual:@"AXCheckBox"] || [role isEqual:@"AXRadioButton"]) {
        id val = ax_attr(el,kAXValueAttribute);
        if ([val isKindOfClass:NSNumber.class] && [val intValue] < 2) check = @([val boolValue]);
    }
    id amount = scroll ? ax_attr(el,kAXValueAttribute) : nil;
    if (![amount isKindOfClass:NSNumber.class]) amount = nil;
    NSString *uid = [NSString stringWithFormat:@"%lu-%@",(unsigned long)CFHash(el),cu_text(info[(id)kAXIdentifierAttribute])];
    return @{@"uid":uid, @"role":role, @"label":label, @"enabled":@(enabled), @"actions":actions,
        @"rect":@[@(lround(rect.origin.x-window.origin.x)),@(lround(rect.origin.y-window.origin.y)),
                  @(lround(rect.size.width)),@(lround(rect.size.height))],
        @"checked":check ?: NSNull.null, @"value": fieldValue ?: NSNull.null,
        @"scroll":amount ? @(lround([amount doubleValue]*10000)) : NSNull.null};
}

typedef int (*CUActive)(const void *);
static BOOL cu_apply(AXUIElementRef el, NSDictionary *request, CUActive active, const void *gate) {
    NSString *op = request[@"action"];
    if ([op isEqual:@"type"]) {
        NSString *text = request[@"text"];
        if (![text isKindOfClass:NSString.class] || text.length > 512 || (gate && !active(gate))) return NO;
        AXUIElementSetAttributeValue(el, kAXFocusedAttribute, kCFBooleanTrue);
        return ax_is_settable(el, kAXValueAttribute) &&
            AXUIElementSetAttributeValue(el,kAXValueAttribute,(__bridge CFStringRef)text)==kAXErrorSuccess;
    }
    if ([op isEqual:@"click"]) {
        if (gate && !active(gate)) return NO;
        return try_ax_press_chain(el);
    }
    NSString *action = nil;
    if ([op isEqual:@"press"]) action = [request[@"key"] isEqual:@"Enter"] ? @"AXConfirm" : @"AXCancel";
    if ([op isEqual:@"scroll"]) {
        BOOL up = [request[@"direction"] isEqual:@"up"];
        action = up ? @"AXScrollUpByPage" : @"AXScrollDownByPage";
        if (![ax_action_names(el) containsObject:action])
            action = up ? (id)kAXDecrementAction : (id)kAXIncrementAction;
    }
    return action && [ax_action_names(el) containsObject:action] && (!gate || active(gate)) &&
        AXUIElementPerformAction(el,(__bridge CFStringRef)action)==kAXErrorSuccess;
}

static void cu_wake(AXObserverRef observer, AXUIElementRef el, CFStringRef event, void *ctx) {
    CFRunLoopStop(CFRunLoopGetCurrent());
}

static void cu_wait(pid_t pid, AXUIElementRef win, double seconds) {
    if (!win) {
        usleep((useconds_t)(seconds * 1000000));
        return;
    }
    AXObserverRef observer = NULL;
    if (AXObserverCreate(pid,cu_wake,&observer)!=kAXErrorSuccess || !observer) {
        usleep((useconds_t)(seconds*1000000)); return;
    }
    for (NSString *event in @[(id)kAXValueChangedNotification,(id)kAXLayoutChangedNotification,
                               (id)kAXSelectedChildrenChangedNotification,(id)kAXUIElementDestroyedNotification])
        AXObserverAddNotification(observer,win,(__bridge CFStringRef)event,NULL);
    CFRunLoopSourceRef source=AXObserverGetRunLoopSource(observer);
    CFRunLoopAddSource(CFRunLoopGetCurrent(),source,kCFRunLoopDefaultMode);
    CFRunLoopRunInMode(kCFRunLoopDefaultMode,seconds,true);
    CFRunLoopRemoveSource(CFRunLoopGetCurrent(),source,kCFRunLoopDefaultMode);
    CFRelease(observer);
}

static NSDictionary *cu_walk(pid_t pid, uint32_t wid, AXUIElementRef win, CGRect bounds, NSDictionary *input, CUActive active, const void *gate) {
    NSDictionary *request = input[@"request"];
    if (request[@"wait"]) {
        cu_wait(pid,win,MIN(200,[request[@"wait"] unsignedIntegerValue])/1000.0);
        return @{};
    }
    NSMutableArray *pending=[NSMutableArray arrayWithObject:(__bridge id)win];
    NSMutableArray *items=[NSMutableArray array];
    CFAbsoluteTime deadline=CFAbsoluteTimeGetCurrent()+1.1;
    BOOL batch=YES;
    NSUInteger visited=0;
    NSDictionary *expected = [request[@"expected"] isKindOfClass:NSDictionary.class] ? request[@"expected"] : nil;
    NSString *expectedUid = cu_text(expected[@"uid"]);
    NSString *expectedLabel = cu_text(expected[@"label"]);
    NSString *expectedRole = cu_text(expected[@"role"]);

    while (pending.count && items.count<160 && ++visited<=1500 && CFAbsoluteTimeGetCurrent()<deadline) {
        if (gate && !active(gate)) return nil;
        __attribute__((objc_precise_lifetime)) id owner=pending.lastObject;
        [pending removeLastObject];
        AXUIElementRef el=(__bridge AXUIElementRef)owner;
        NSArray *children=nil;
        NSDictionary *item=cu_element(el,bounds,&batch,&children);
        for (id child in children.reverseObjectEnumerator) {
            if (pending.count>=1500) break;
            [pending addObject:child];
        }
        if (!item) continue;
        if (request[@"action"] && expected) {
            BOOL sameTarget = [item isEqual:expected] ||
                (expectedUid.length > 0 && [item[@"uid"] isEqual:expectedUid]) ||
                (expectedLabel.length > 0 && [item[@"label"] isEqual:expectedLabel] && [item[@"role"] isEqual:expectedRole]);
            if (sameTarget) {
                if (![item[@"enabled"] boolValue]) return nil;
                CGRect current;
                if (!cu_window_onscreen(pid, wid, &current)) return nil;
                return @{@"dispatched":@(cu_apply(el,request,active,gate))};
            }
        }
        [items addObject:item];
    }
    if (request[@"action"]) return @{@"dispatched": @NO};
    return @{@"title":input[@"title"] ?: @"",@"elements":items,@"width":@(lround(bounds.size.width)),@"height":@(lround(bounds.size.height))};
}

int soteria_controls(int pid, uint32_t wid, const uint8_t *bytes, size_t len, uint8_t *out, size_t cap, CUActive active, const void *gate) {
    @autoreleasepool {
        if (pid<=0 || pid_is_host_ancestor(pid)) return -1;
        NSDictionary *input=[NSJSONSerialization JSONObjectWithData:[NSData dataWithBytes:bytes length:len] options:0 error:nil];
        if (![input isKindOfClass:NSDictionary.class]) return -1;
        NSRunningApplication *app=[NSRunningApplication runningApplicationWithProcessIdentifier:pid];
        if (!cu_app_matches(app, pid, wid, input[@"app"])) return -1;
        CGRect bounds;
        if (!cu_window_onscreen(pid, wid, &bounds)) return -1;
        NSDictionary *request = [input[@"request"] isKindOfClass:NSDictionary.class] ? input[@"request"] : @{};
        NSDictionary *response=nil;
        if ([request[@"check"] boolValue]) {
            response=@{};
        } else if (request[@"wait"]) {
            usleep((useconds_t)(MIN(200, [request[@"wait"] unsignedIntegerValue]) * 1000));
            response=@{};
        } else {
            if (AXIsProcessTrusted()) {
                enable_web_ax_if_needed(pid);
            }
            AXUIElementRef root=AXIsProcessTrusted() ? AXUIElementCreateApplication(pid) : NULL;
            AXUIElementRef win=NULL;
            if (root) {
                AXUIElementSetMessagingTimeout(root,0.45f);
                win=resolve_ax_window_for_cg(root,wid,bounds);
                CFRelease(root);
            }
            if (win) {
                response=cu_walk(pid,wid,win,bounds,input,active,gate);
                CFRelease(win);
            } else if (request[@"action"]) {
                // Allow caller to fall back cleanly to CGEvent coordinate dispatch when AX window isn't exposed.
                response=@{@"dispatched": @NO};
            } else {
                response=@{@"title":input[@"title"] ?: @"",@"width":@(lround(bounds.size.width)),
                    @"height":@(lround(bounds.size.height)),@"elements":@[],@"unavailable":@YES};
            }
        }
        if (!response || !cu_window_onscreen(pid, wid, NULL)) return -1;
        NSData *result=[NSJSONSerialization dataWithJSONObject:response options:0 error:nil];
        if (!result || result.length>cap) return -1;
        memcpy(out,result.bytes,result.length);
        return (int)result.length;
    }
}
