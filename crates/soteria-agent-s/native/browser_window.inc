// Soteria private WebKit surface. Scripts are fixed at build time and run
// in a separate content world. Neither the model nor the page supplies code.
@interface SoteriaWebController : SoteriaHudController <WKNavigationDelegate, WKUIDelegate>
@property (nonatomic,strong) WKWebView *web;
@property (nonatomic,strong) WKContentWorld *controlWorld;
@property (nonatomic,copy) NSString *program;
@property (nonatomic,copy) NSString *origin;
@property (nonatomic,copy) NSString *blockedOrigin;
@property (nonatomic,strong) NSNumber *opening;
@end

static BOOL cu_www_equivalent_origin(NSString *a, NSString *b) {
    if (!a.length || !b.length) return NO;
    if ([a isEqual:b]) return YES;
    NSURLComponents *ca = [NSURLComponents componentsWithString:a];
    NSURLComponents *cb = [NSURLComponents componentsWithString:b];
    if (!ca || !cb || !ca.scheme || !cb.scheme || !ca.host || !cb.host) return NO;
    // Allow apex <-> www only on HTTPS (never downgrade scheme) and matching port.
    if (![ca.scheme.lowercaseString isEqual:@"https"] || ![cb.scheme.lowercaseString isEqual:@"https"]) return NO;
    if (ca.port != cb.port && ![ca.port isEqual:cb.port]) return NO;
    NSString *ha = ca.host.lowercaseString;
    NSString *hb = cb.host.lowercaseString;
    return [ha isEqual:[NSString stringWithFormat:@"www.%@", hb]]
        || [hb isEqual:[NSString stringWithFormat:@"www.%@", ha]];
}

static NSString *cu_origin(NSURL *url) {
    if (!url || url.user || url.password || !url.host.length) return nil;
    NSString *scheme=url.scheme.lowercaseString;
    if (![scheme isEqual:@"https"] && ![scheme isEqual:@"http"]) return nil;
    NSString *port=@"";
    if (url.port && url.port.integerValue!=([scheme isEqual:@"https"]?443:80))
        port=[NSString stringWithFormat:@":%@",url.port];
    NSString *host=url.host.lowercaseString;
    if ([host containsString:@":"] && ![host hasPrefix:@"["]) host=[NSString stringWithFormat:@"[%@]",host];
    return [NSString stringWithFormat:@"%@://%@%@",scheme,host,port];
}

@implementation SoteriaWebController
- (void)setup {
    [NSApp setActivationPolicy:NSApplicationActivationPolicyAccessory];
    NSRect screen=NSScreen.mainScreen.visibleFrame;
    CGFloat width=MIN(920,MAX(560,screen.size.width*0.58));
    CGFloat height=MIN(700,MAX(400,screen.size.height*0.65));
    NSRect frame=NSMakeRect(NSMaxX(screen)-width-12,NSMinY(screen)+12,width,height);
    self.pillPanel=[[NSPanel alloc] initWithContentRect:frame styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskNonactivatingPanel | NSWindowStyleMaskResizable backing:NSBackingStoreBuffered defer:NO];
    self.pillPanel.title=@"Soteria · Private browser";
    self.pillPanel.hidesOnDeactivate=NO;
    self.pillPanel.contentMinSize=NSMakeSize(480,340);
    self.pillPanel.releasedWhenClosed=NO;
    WKWebViewConfiguration *config=[WKWebViewConfiguration new];
    config.websiteDataStore=WKWebsiteDataStore.nonPersistentDataStore;
    config.preferences.javaScriptCanOpenWindowsAutomatically=NO;
    self.controlWorld=[WKContentWorld worldWithName:@"SoteriaWindow"];
    self.web=[[WKWebView alloc] initWithFrame:NSMakeRect(0,44,width,height-44) configuration:config];
    self.web.autoresizingMask=NSViewWidthSizable|NSViewHeightSizable;
    self.web.navigationDelegate=self;
    self.web.UIDelegate=self;
    [self.pillPanel.contentView addSubview:self.web];
    self.reticleView=[[SoteriaPreviewReticleView alloc] initWithFrame:self.web.frame];
    self.reticleView.autoresizingMask=self.web.autoresizingMask;
    [self.pillPanel.contentView addSubview:self.reticleView];
    self.detailLabel=[NSTextField labelWithString:@"Waiting for page"];
    self.detailLabel.frame=NSMakeRect(12,13,width-315,20);
    self.detailLabel.autoresizingMask=NSViewWidthSizable;
    [self.pillPanel.contentView addSubview:self.detailLabel];
    [self installButtons:YES];
#ifndef SOTERIA_FIXTURE
    [self.pillPanel orderFrontRegardless];
#endif
}
- (BOOL)allowed:(NSURL *)url {return self.origin && [self.origin isEqual:cu_origin(url)];}
- (BOOL)allowNavigationURL:(NSURL *)url isMain:(BOOL)isMain {
    NSString *cand = cu_origin(url);
    if (!cand) return NO;
    if (self.origin && [self.origin isEqual:cand]) return YES;
    if (self.opening && isMain && cu_www_equivalent_origin(self.origin, cand)) {
        self.origin = cand;
        self.pillPanel.title = [@"Soteria · " stringByAppendingString:self.origin];
        return YES;
    }
    if (isMain) self.blockedOrigin = cand;
    return NO;
}
- (void)webView:(WKWebView *)web decidePolicyForNavigationAction:(WKNavigationAction *)action decisionHandler:(void (^)(WKNavigationActionPolicy))handler {
    BOOL isMain = action.targetFrame && action.targetFrame.isMainFrame;
    BOOL ok = action.targetFrame && [self allowNavigationURL:action.request.URL isMain:isMain] && !action.shouldPerformDownload;
    handler(ok ? WKNavigationActionPolicyAllow : WKNavigationActionPolicyCancel);
}
- (void)webView:(WKWebView *)web decidePolicyForNavigationResponse:(WKNavigationResponse *)response decisionHandler:(void (^)(WKNavigationResponsePolicy))handler {
    BOOL ok = response.canShowMIMEType && [self allowNavigationURL:response.response.URL isMain:response.isForMainFrame];
    handler(ok ? WKNavigationResponsePolicyAllow : WKNavigationResponsePolicyCancel);
}
- (void)webView:(WKWebView *)web didReceiveAuthenticationChallenge:(NSURLAuthenticationChallenge *)challenge completionHandler:(void (^)(NSURLSessionAuthChallengeDisposition,NSURLCredential *))handler {
    BOOL tls=[challenge.protectionSpace.authenticationMethod isEqual:NSURLAuthenticationMethodServerTrust];
    handler(tls?NSURLSessionAuthChallengePerformDefaultHandling:NSURLSessionAuthChallengeCancelAuthenticationChallenge,nil);
}
- (void)webView:(WKWebView *)web runOpenPanelWithParameters:(WKOpenPanelParameters *)parameters initiatedByFrame:(WKFrameInfo *)frame completionHandler:(void (^)(NSArray<NSURL *> *))handler {handler(nil);}
- (void)webView:(WKWebView *)web requestMediaCapturePermissionForOrigin:(WKSecurityOrigin *)origin initiatedByFrame:(WKFrameInfo *)frame type:(WKMediaCaptureType)type decisionHandler:(void (^)(WKPermissionDecision))handler {handler(WKPermissionDecisionDeny);}
- (void)webView:(WKWebView *)web didFinishNavigation:(WKNavigation *)nav {
    if (self.opening) {self.blockedOrigin=nil;cu_reply(self.opening,@{});self.opening=nil;}
    self.detailLabel.stringValue=@"Ready";
}
- (void)webView:(WKWebView *)web didFailNavigation:(WKNavigation *)nav withError:(NSError *)error {
    if (self.opening) {
        NSString *msg = self.blockedOrigin.length
            ? [NSString stringWithFormat:@"Private page navigation blocked cross-origin redirect to %@", self.blockedOrigin]
            : (error.localizedDescription.length
                ? [NSString stringWithFormat:@"Private page navigation failed: %@", error.localizedDescription]
                : @"Private page navigation failed");
        self.blockedOrigin = nil;
        cu_reply(self.opening,@{@"error":msg});
        self.opening=nil;
    }
}
- (void)webView:(WKWebView *)web didFailProvisionalNavigation:(WKNavigation *)nav withError:(NSError *)error {
    [self webView:web didFailNavigation:nav withError:error];
}
- (void)takeOver:(id)sender {
    self.paused=YES;
    self.pauseButton.title=@"Resume";
    self.reticleView.hidden=YES;
    self.detailLabel.stringValue=@"Manual control";
    cu_emit(@{@"event":@"pause"});
    [self.pillPanel makeKeyAndOrderFront:nil];
    [self.pillPanel makeFirstResponder:self.web];
}
- (void)applyCommand:(NSDictionary *)cmd {
    NSNumber *rid=cmd[@"id"];
#ifdef SOTERIA_FIXTURE
    // The offscreen fixture exercises the same controls as the preview buttons.
    if ([cmd[@"type"] isEqual:@"test-toggle"]) {
        [self pauseControl:nil];
        cu_reply(rid,@{});
        return;
    }
    if ([cmd[@"type"] isEqual:@"test-stop"]) { [self stopControl:nil]; return; }
#endif
    if (self.paused) {cu_reply(rid,@{@"error":@"User paused control"});return;}
    if ([cmd[@"type"] isEqual:@"show"]) {
        self.reticleView.hasNormCursor=YES;
        self.reticleView.normX=[cmd[@"norm_x"] doubleValue];
        self.reticleView.normY=[cmd[@"norm_y"] doubleValue];
        self.reticleView.clickPulse=[cmd[@"click_pulse"] boolValue];
        [self.reticleView setNeedsDisplay:YES];
        self.detailLabel.stringValue=cmd[@"detail"] ?: @"Working";
        return;
    }
    if ([cmd[@"type"] isEqual:@"open"] && !self.origin) {
        NSURL *url=[NSURL URLWithString:cmd[@"url"]];
        self.origin=cu_origin(url);
        if (!self.origin) {cu_reply(rid,@{@"error":@"Invalid origin"});return;}
        self.pillPanel.title=[@"Soteria · " stringByAppendingString:self.origin];
        self.blockedOrigin=nil;
        self.opening=rid;
        [self.web loadRequest:[NSURLRequest requestWithURL:url]];
        return;
    }
    if (![self allowed:self.web.URL]) {cu_reply(rid,@{@"error":@"Page outside approved origin"});return;}
    if ([cmd[@"type"] isEqual:@"capture"]) {
        WKSnapshotConfiguration *config=[WKSnapshotConfiguration new];
        config.snapshotWidth=@(MIN(1280,self.web.bounds.size.width));
        [self.web takeSnapshotWithConfiguration:config completionHandler:^(NSImage *image,NSError *error){
            NSBitmapImageRep *rep=image ? [NSBitmapImageRep imageRepWithData:image.TIFFRepresentation] : nil;
            NSData *data=[rep representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
            if (!data || error || self.paused || ![self allowed:self.web.URL] || data.length>4500000)
                cu_reply(rid,@{@"error":@"No stable frame"});
            else cu_reply(rid,@{@"png":[data base64EncodedStringWithOptions:0]});
        }];
        return;
    }
    if (![cmd[@"type"] isEqual:@"dom"]) {cu_reply(rid,@{@"error":@"Unknown operation"});return;}
    [self.web callAsyncJavaScript:self.program arguments:@{@"request":cmd[@"request"]} inFrame:nil
        inContentWorld:self.controlWorld completionHandler:^(id result,NSError *error){
            if (error || self.paused || ![self allowed:self.web.URL] || !result)
                cu_reply(rid,@{@"error":@"Document changed or unavailable. Observe again."});
            else cu_reply(rid,result);
        }];
}
@end
