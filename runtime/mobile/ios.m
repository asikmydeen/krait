// UIKit owns the scene and keyboard. WebKit runs the bundled Saanru page under a stable local origin.
#import <UIKit/UIKit.h>
#import <WebKit/WebKit.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>

@interface SaanruAssets : NSObject <WKURLSchemeHandler>
@property(nonatomic, copy) NSString *root;
@end

@implementation SaanruAssets
- (instancetype)init {
    if ((self = [super init])) {
        _root = [[NSBundle.mainBundle.resourcePath stringByAppendingPathComponent:@"www"] stringByResolvingSymlinksInPath];
    }
    return self;
}

- (void)webView:(WKWebView *)view startURLSchemeTask:(id<WKURLSchemeTask>)task {
    NSURL *url = task.request.URL;
    NSString *path = [(url.path ?: @"") stringByTrimmingCharactersInSet:[NSCharacterSet characterSetWithCharactersInString:@"/"]];
    if (path.length == 0) path = @"index.html";
    NSString *file = [[[self.root stringByAppendingPathComponent:path] stringByStandardizingPath] stringByResolvingSymlinksInPath];
    NSData *data = nil;
    if ([url.host isEqualToString:@"app"] && [file hasPrefix:[self.root stringByAppendingString:@"/"]]) {
        data = [NSData dataWithContentsOfFile:file options:NSDataReadingMappedIfSafe error:NULL];
    }
    if (!data) {
        [task didFailWithError:[NSError errorWithDomain:NSURLErrorDomain code:NSURLErrorFileDoesNotExist userInfo:nil]];
        return;
    }
    NSString *ext = file.pathExtension.lowercaseString;
    NSString *mime = [ext isEqualToString:@"wasm"] ? @"application/wasm" :
                     [ext isEqualToString:@"js"] ? @"text/javascript" :
                     [UTType typeWithFilenameExtension:ext].preferredMIMEType ?: @"application/octet-stream";
    NSHTTPURLResponse *response = [[NSHTTPURLResponse alloc] initWithURL:url statusCode:200 HTTPVersion:@"HTTP/1.1" headerFields:@{@"Content-Type": mime}];
    [task didReceiveResponse:response];
    [task didReceiveData:data];
    [task didFinish];
}

- (void)webView:(WKWebView *)view stopURLSchemeTask:(id<WKURLSchemeTask>)task {}
@end

@interface SaanruScene : UIResponder <UIWindowSceneDelegate, WKNavigationDelegate>
@property(nonatomic, strong) UIWindow *window;
@end

@implementation SaanruScene
- (void)scene:(UIScene *)scene willConnectToSession:(UISceneSession *)session options:(UISceneConnectionOptions *)options {
    UIWindowScene *windowScene = (UIWindowScene *)scene;
    self.window = [[UIWindow alloc] initWithWindowScene:windowScene];
    UIViewController *screen = [UIViewController new];
    screen.view.backgroundColor = UIColor.systemBackgroundColor;
    WKWebViewConfiguration *config = [WKWebViewConfiguration new];
    // Keep the origin used by settings in existing installations.
    [config setURLSchemeHandler:[SaanruAssets new] forURLScheme:@"krait"];
    WKWebView *web = [[WKWebView alloc] initWithFrame:CGRectZero configuration:config];
    web.navigationDelegate = self;
    web.translatesAutoresizingMaskIntoConstraints = NO;
    [screen.view addSubview:web];
    UILayoutGuide *safe = screen.view.safeAreaLayoutGuide;
    [NSLayoutConstraint activateConstraints:@[
        [web.leadingAnchor constraintEqualToAnchor:safe.leadingAnchor], [web.trailingAnchor constraintEqualToAnchor:safe.trailingAnchor],
        [web.topAnchor constraintEqualToAnchor:safe.topAnchor], [web.bottomAnchor constraintEqualToAnchor:safe.bottomAnchor]
    ]];
    self.window.rootViewController = screen;
    [self.window makeKeyAndVisible];
    [web loadRequest:[NSURLRequest requestWithURL:[NSURL URLWithString:@"krait://app/index.html"]]];
}

- (void)webView:(WKWebView *)web decidePolicyForNavigationAction:(WKNavigationAction *)action decisionHandler:(void (^)(WKNavigationActionPolicy))decide {
    NSURL *url = action.request.URL;
    BOOL local = [url.scheme isEqualToString:@"krait"] && [url.host isEqualToString:@"app"];
    if (!local && action.navigationType == WKNavigationTypeLinkActivated &&
        ([url.scheme isEqualToString:@"https"] || [url.scheme isEqualToString:@"http"])) {
        [UIApplication.sharedApplication openURL:url options:@{} completionHandler:nil];
    }
    decide(local ? WKNavigationActionPolicyAllow : WKNavigationActionPolicyCancel);
}
@end

@interface SaanruApplication : UIResponder <UIApplicationDelegate>
@end
@implementation SaanruApplication
@end

int main(int argc, char **argv) {
    @autoreleasepool { return UIApplicationMain(argc, argv, nil, NSStringFromClass(SaanruApplication.class)); }
}
