// Soteria window controls. Included in macos_bridge.m so observation and
// dispatch use exactly the same public AX and CG window identity checks.
static NSString *cu_text(id value) {
    if (![value isKindOfClass:NSString.class]) return @"";
    NSString *s = [value stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet];
    return s.length <= 160 ? s : [s substringWithRange:[s rangeOfComposedCharacterSequencesForRange:NSMakeRange(0,160)]];
}

static NSDictionary *cu_element(AXUIElementRef el, CGRect window, BOOL *batch, NSArray **children) {
    NSDictionary *kind = ax_batch(el, batch, @[(id)kAXRoleAttribute,(id)kAXSubroleAttribute]);
    NSString *role = cu_text(kind[(id)kAXRoleAttribute]);
    if (!role.length || [role isEqual:@"AXMenuBar"] ||
        [kind[(id)kAXSubroleAttribute] isEqual:(id)kAXSecureTextFieldSubrole]) return nil;
    id list = ax_attr(el, kAXChildrenAttribute);
    if ([list isKindOfClass:NSArray.class]) *children = list;
    BOOL text = [role isEqual:@"AXTextField"] || [role isEqual:@"AXTextArea"];
    BOOL scroll = [role isEqual:@"AXScrollArea"] || [role isEqual:@"AXScrollBar"];
    BOOL button = [@[@"AXButton",@"AXLink",@"AXRadioButton",@"AXCheckBox",@"AXPopUpButton",@"AXDisclosureTriangle"] containsObject:role];
    if (!text && !scroll && !button && ![@[@"AXHeading",@"AXStaticText",@"AXImage"] containsObject:role]) return nil;
    NSDictionary *info = ax_batch(el,batch,@[(id)kAXTitleAttribute,(id)kAXDescriptionAttribute,
        (id)kAXEnabledAttribute,(id)kAXPositionAttribute,(id)kAXSizeAttribute,(id)kAXIdentifierAttribute]);
    CGRect rect = CGRectZero;
    if (!ax_rect_from_values(info[(id)kAXPositionAttribute],info[(id)kAXSizeAttribute],&rect)) return nil;
    rect = CGRectIntersection(window,rect);
    if (CGRectIsEmpty(rect) || rect.size.width < 2 || rect.size.height < 2) return nil;
    BOOL enabled = [info[(id)kAXEnabledAttribute] boolValue];
    NSString *label = cu_text(info[(id)kAXTitleAttribute]);
    if (!label.length) label = cu_text(info[(id)kAXDescriptionAttribute]);
    if (!label.length && !text) label = cu_text(ax_attr(el,kAXValueAttribute));
    NSMutableArray *actions = [NSMutableArray array];
    // Preserve the exact prior value locally. Do not replace large text areas.
    id fieldValue = text ? ax_attr(el,kAXValueAttribute) : nil;
    if (text && (![fieldValue isKindOfClass:NSString.class] || [fieldValue length]>512)) return nil;
    NSArray *names = enabled && (button || text || scroll) ? ax_action_names(el) : @[];
    if (button && [names containsObject:(id)kAXPressAction]) [actions addObject:@"click"];
    if (text && enabled && ax_is_settable(el,kAXValueAttribute)) [actions addObject:@"type"];
    if (text && ([names containsObject:@"AXConfirm"] || [names containsObject:@"AXCancel"])) [actions addObject:@"press"];
    if (scroll && ([names containsObject:@"AXScrollDownByPage"] || [names containsObject:@"AXScrollUpByPage"] ||
        [names containsObject:(id)kAXIncrementAction] || [names containsObject:(id)kAXDecrementAction])) [actions addObject:@"scroll"];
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
        return [text isKindOfClass:NSString.class] && text.length<=512 && active(gate) &&
            AXUIElementSetAttributeValue(el,kAXValueAttribute,(__bridge CFStringRef)text)==kAXErrorSuccess;
    }
    NSString *action = nil;
    if ([op isEqual:@"click"]) action = (id)kAXPressAction;
    if ([op isEqual:@"press"]) action = [request[@"key"] isEqual:@"Enter"] ? @"AXConfirm" : @"AXCancel";
    if ([op isEqual:@"scroll"]) {
        BOOL up = [request[@"direction"] isEqual:@"up"];
        action = up ? @"AXScrollUpByPage" : @"AXScrollDownByPage";
        if (![ax_action_names(el) containsObject:action])
            action = up ? (id)kAXDecrementAction : (id)kAXIncrementAction;
    }
    return action && [ax_action_names(el) containsObject:action] && active(gate) &&
        AXUIElementPerformAction(el,(__bridge CFStringRef)action)==kAXErrorSuccess;
}

static void cu_wake(AXObserverRef observer, AXUIElementRef el, CFStringRef event, void *ctx) {
    CFRunLoopStop(CFRunLoopGetCurrent());
}

static void cu_wait(pid_t pid, AXUIElementRef win, double seconds) {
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
    CFAbsoluteTime deadline=CFAbsoluteTimeGetCurrent()+1.2;
    BOOL batch=YES;
    NSUInteger visited=0;
    while (pending.count && items.count<120 && ++visited<=1200 && CFAbsoluteTimeGetCurrent()<deadline) {
        if (gate && !active(gate)) return nil;
        __attribute__((objc_precise_lifetime)) id owner=pending.lastObject;
        [pending removeLastObject];
        AXUIElementRef el=(__bridge AXUIElementRef)owner;
        NSArray *children=nil;
        NSDictionary *item=cu_element(el,bounds,&batch,&children);
        for (id child in children.reverseObjectEnumerator) {
            if (pending.count>=1200) break;
            [pending addObject:child];
        }
        if (!item) continue;
        if (request[@"action"] && [item isEqual:request[@"expected"]]) {
            if (![item[@"actions"] containsObject:request[@"action"]] || ![item[@"enabled"] boolValue]) return nil;
            AXUIElementRef parent=(__bridge AXUIElementRef)ax_attr(el,kAXWindowAttribute);
            if (!parent || !CFEqual(parent,win)) return nil;
            CGRect current;
            if (!get_cg_window_bounds(pid,wid,&current) || !CGRectEqualToRect(current,bounds) ||
                !preview_target_matches(pid,wid,input[@"title"])) return nil;
            return @{@"dispatched":@(cu_apply(el,request,active,gate))};
        }
        [items addObject:item];
    }
    if (request[@"action"]) return nil;
    return @{@"title":input[@"title"],@"elements":items,@"width":@(lround(bounds.size.width)),@"height":@(lround(bounds.size.height))};
}

int soteria_controls(int pid, uint32_t wid, const uint8_t *bytes, size_t len, uint8_t *out, size_t cap, CUActive active, const void *gate) {
    @autoreleasepool {
        if (pid<=0 || pid_is_host_ancestor(pid)) return -1;
        NSDictionary *input=[NSJSONSerialization JSONObjectWithData:[NSData dataWithBytes:bytes length:len] options:0 error:nil];
        NSRunningApplication *app=[NSRunningApplication runningApplicationWithProcessIdentifier:pid];
        if (!app || ![app.bundleIdentifier isEqual:input[@"app"]] || !preview_target_matches(pid,wid,input[@"title"])) return -1;
        CGRect bounds;
        if (!get_cg_window_bounds(pid,wid,&bounds)) return -1;
        NSDictionary *response=nil;
        if ([input[@"request"][@"check"] boolValue]) {
            response=@{};
        } else {
            AXUIElementRef root=AXIsProcessTrusted() ? AXUIElementCreateApplication(pid) : NULL;
            AXUIElementRef win=NULL;
            if (root) {
                AXUIElementSetMessagingTimeout(root,0.35f);
                win=resolve_ax_window_for_cg(root,wid,bounds);
                CFRelease(root);
            }
            if (win) {
                response=cu_walk(pid,wid,win,bounds,input,active,gate);
                CFRelease(win);
            } else if (![input[@"request"] count]) {
                // The selected CG window can still support approved pixels only.
                response=@{@"title":input[@"title"],@"width":@(lround(bounds.size.width)),
                    @"height":@(lround(bounds.size.height)),@"elements":@[],@"unavailable":@YES};
            }
        }
        if (!response || !preview_target_matches(pid,wid,input[@"title"])) return -1;
        NSData *result=[NSJSONSerialization dataWithJSONObject:response options:0 error:nil];
        if (!result || result.length>cap) return -1;
        memcpy(out,result.bytes,result.length);
        return (int)result.length;
    }
}
