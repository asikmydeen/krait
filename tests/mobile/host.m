// UIKit owns the controls. The value shown to the user comes from the Saanru library.
#import <UIKit/UIKit.h>
#import "pixels.h"

@interface PixelScreen : UIViewController
@property(nonatomic, strong) UITextField *input;
@property(nonatomic, strong) UIButton *apply;
@property(nonatomic, strong) UILabel *result;
@end

@implementation PixelScreen
- (void)loadView {
    self.input = [[UITextField alloc] init];
    self.input.accessibilityLabel = @"Packed pixel in hexadecimal";
    self.apply = [UIButton buttonWithType:UIButtonTypeSystem];
    [self.apply setTitle:@"Read green channel" forState:UIControlStateNormal];
    [self.apply addTarget:self action:@selector(updatePixel) forControlEvents:UIControlEventTouchUpInside];
    self.result = [[UILabel alloc] init];
    self.result.isAccessibilityElement = YES;
    self.result.accessibilityLabel = @"Green channel";
    UIStackView *stack = [[UIStackView alloc] initWithArrangedSubviews:@[self.input, self.apply, self.result]];
    stack.axis = UILayoutConstraintAxisVertical;
    self.view = stack;
}

- (void)updatePixel {
    NSScanner *scanner = [NSScanner scannerWithString:self.input.text];
    unsigned int pixel = 0;
    NSString *value = @"Invalid pixel";
    if (self.input.text.length == 8 && [scanner scanHexInt:&pixel] && scanner.isAtEnd) {
        value = [NSString stringWithFormat:@"%u", pixels_green(pixel)];
    }
    self.result.text = value;
    self.result.accessibilityValue = value;
}
@end

@interface Host : UIResponder <UIApplicationDelegate>
@end
@implementation Host
@end

@interface PixelScene : UIResponder <UIWindowSceneDelegate>
@property(nonatomic, strong) UIWindow *window;
@end

@implementation PixelScene
- (void)scene:(UIScene *)scene willConnectToSession:(UISceneSession *)session
      options:(UISceneConnectionOptions *)options {
    self.window = [[UIWindow alloc] initWithWindowScene:(UIWindowScene *)scene];
    self.window.rootViewController = [[PixelScreen alloc] init];
    [self.window makeKeyAndVisible];
    dispatch_async(dispatch_get_main_queue(), ^{ [self exerciseControls]; });
}

- (void)exerciseControls {
    __weak PixelScreen *disposed;
    __weak UILabel *disposedLabel;
    NSMutableArray *events = [NSMutableArray array];
    @autoreleasepool {
        PixelScreen *screen = (PixelScreen *)self.window.rootViewController;
        disposed = screen;
        disposedLabel = screen.result;
        for (NSString *input in @[@"12345678", @"0000ff00", @"invalid!"]) {
            screen.input.text = input;
            [screen.apply sendActionsForControlEvents:UIControlEventTouchUpInside];
            [events addObject:@[screen.result.text, screen.result.accessibilityLabel,
                                screen.result.accessibilityValue, @(screen.result.isAccessibilityElement)]];
        }
        self.window.rootViewController = [[UIViewController alloc] init];
    }
    // UIKit can retain the old view hierarchy until the next run-loop transaction.
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, NSEC_PER_SEC), dispatch_get_main_queue(), ^{
        NSDictionary *report = @{@"events": events, @"disposed": @(disposed == nil && disposedLabel == nil)};
        NSURL *dir = [[NSFileManager defaultManager] URLsForDirectory:NSDocumentDirectory inDomains:NSUserDomainMask].firstObject;
        NSData *data = [NSJSONSerialization dataWithJSONObject:report options:0 error:NULL];
        [data writeToURL:[dir URLByAppendingPathComponent:@"result.json"] atomically:YES];
    });
}
@end

int main(int argc, char **argv) {
    @autoreleasepool { return UIApplicationMain(argc, argv, nil, NSStringFromClass(Host.class)); }
}
