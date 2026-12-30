// The "PC Updates" tab of the Mac's System Settings: what os/updates/mac-updates on the PC says, and
// its buttons. It reaches the PC through the daemon add-tab.sh adds, by that daemon's socket file.
// Part of macOS on a PC, GPL-2.0-or-later OR LGPL-3.0-or-later.
#import <PreferencePanes/PreferencePanes.h>
#include <sys/socket.h>
#include <sys/un.h>

static NSString *const kSocket = @"/var/run/local.macos-on-a-pc.updates.sock";

// One request, start to end; nil where the PC doesn't answer with what mac-updates says.
static NSDictionary *Ask(NSString *method, NSString *path) {
    const char *at = getenv("MAC_UPDATES_SOCKET"); // for tests
    struct sockaddr_un to = {.sun_family = AF_UNIX};
    strlcpy(to.sun_path, at ?: kSocket.fileSystemRepresentation, sizeof to.sun_path);
    int s = socket(AF_UNIX, SOCK_STREAM, 0);
    if (s < 0) return nil;
    struct timeval limit = {.tv_sec = 15};
    int one = 1;
    setsockopt(s, SOL_SOCKET, SO_RCVTIMEO, &limit, sizeof limit);
    setsockopt(s, SOL_SOCKET, SO_SNDTIMEO, &limit, sizeof limit);
    setsockopt(s, SOL_SOCKET, SO_NOSIGPIPE, &one, sizeof one);
    NSMutableData *got = [NSMutableData data];
    NSData *ask = [[NSString stringWithFormat:@"%@ %@ HTTP/1.0\r\nHost: 10.0.2.2:8137\r\nX-Mac-Updates: 1\r\n\r\n",
                                              method, path] dataUsingEncoding:NSUTF8StringEncoding];
    if (connect(s, (struct sockaddr *)&to, sizeof to) == 0 &&
        send(s, ask.bytes, ask.length, 0) == (ssize_t)ask.length) {
        char part[4096];
        ssize_t n;
        while ((n = recv(s, part, sizeof part, 0)) > 0 && got.length < 1 << 20) [got appendBytes:part length:(NSUInteger)n];
    }
    close(s);
    NSRange body = [got rangeOfData:[NSData dataWithBytes:"\r\n\r\n" length:4] options:0 range:NSMakeRange(0, got.length)];
    if (body.location == NSNotFound) return nil;
    id said = [NSJSONSerialization JSONObjectWithData:[got subdataWithRange:NSMakeRange(NSMaxRange(body), got.length - NSMaxRange(body))]
                                              options:0 error:nil];
    return [said isKindOfClass:NSDictionary.class] && [said[@"phase"] isKindOfClass:NSString.class] ? said : nil;
}

@interface PCUpdatesPane : NSPreferencePane
@end

@implementation PCUpdatesPane {
    NSTextField *_title, *_detail, *_listTitle, *_note;
    NSProgressIndicator *_bar;
    NSTextView *_list;
    NSScrollView *_scroll;
    NSButton *_button;
    NSSwitch *_auto;
    NSTimer *_timer;
    dispatch_queue_t _queue;
    BOOL _asking, _install;
}

static NSTextField *Label(CGFloat size, NSFontWeight weight, NSColor *color) {
    NSTextField *l = [NSTextField wrappingLabelWithString:@""];
    l.font = [NSFont systemFontOfSize:size weight:weight];
    l.textColor = color;
    l.selectable = NO;
    [l setContentCompressionResistancePriority:NSLayoutPriorityRequired forOrientation:NSLayoutConstraintOrientationVertical];
    return l;
}

- (NSView *)loadMainView {
    const CGFloat width = 560, inside = width - 48;
    _queue = dispatch_queue_create("local.macos-on-a-pc.updates", DISPATCH_QUEUE_SERIAL);
    NSImageView *icon = [NSImageView imageViewWithImage:[[NSImage alloc] initWithContentsOfFile:[self.bundle pathForResource:@"icon" ofType:@"png"]] ?: [NSImage new]];
    icon.imageScaling = NSImageScaleProportionallyUpOrDown;
    [icon.widthAnchor constraintEqualToConstant:56].active = YES;
    [icon.heightAnchor constraintEqualToConstant:56].active = YES;
    _title = Label(17, NSFontWeightSemibold, NSColor.labelColor);
    _detail = Label(12, NSFontWeightRegular, NSColor.secondaryLabelColor);
    NSStackView *words = [NSStackView stackViewWithViews:@[ _title, _detail ]];
    words.orientation = NSUserInterfaceLayoutOrientationVertical;
    words.alignment = NSLayoutAttributeLeading;
    words.spacing = 3;
    _button = [NSButton buttonWithTitle:@"Check Now" target:self action:@selector(press:)];
    [_button setContentCompressionResistancePriority:NSLayoutPriorityRequired forOrientation:NSLayoutConstraintOrientationHorizontal];
    [_button setContentHuggingPriority:NSLayoutPriorityRequired forOrientation:NSLayoutConstraintOrientationHorizontal];
    NSStackView *top = [NSStackView stackViewWithViews:@[ icon, words, _button ]];
    top.spacing = 14;
    top.distribution = NSStackViewDistributionFill; // the words take the room, and the button ends the row
    [words setHuggingPriority:1 forOrientation:NSLayoutConstraintOrientationHorizontal];

    _bar = [NSProgressIndicator new];
    _bar.style = NSProgressIndicatorStyleBar;
    _bar.indeterminate = YES;

    NSTextField *autoLabel = Label(13, NSFontWeightRegular, NSColor.labelColor);
    autoLabel.stringValue = @"Install updates automatically";
    _auto = [NSSwitch new];
    _auto.target = self;
    _auto.action = @selector(turn:);
    _auto.accessibilityLabel = autoLabel.stringValue;
    [_auto setContentHuggingPriority:NSLayoutPriorityRequired forOrientation:NSLayoutConstraintOrientationHorizontal];
    NSStackView *autoRow = [NSStackView stackViewWithViews:@[ autoLabel, _auto ]];
    autoRow.distribution = NSStackViewDistributionFill;
    [autoLabel setContentHuggingPriority:1 forOrientation:NSLayoutConstraintOrientationHorizontal];

    _listTitle = Label(13, NSFontWeightSemibold, NSColor.labelColor);
    _listTitle.stringValue = @"What’s new";
    _scroll = [NSTextView scrollableTextView];
    _scroll.borderType = NSNoBorder;
    _scroll.drawsBackground = NO;
    _list = _scroll.documentView;
    _list.editable = NO;
    _list.drawsBackground = NO;
    _list.font = [NSFont systemFontOfSize:12];
    _list.textColor = NSColor.labelColor;
    [_scroll.heightAnchor constraintEqualToConstant:130].active = YES;
    _note = Label(11, NSFontWeightRegular, NSColor.secondaryLabelColor);

    NSStackView *all = [NSStackView stackViewWithViews:@[ top, _bar, [NSBox new], autoRow, _listTitle, _scroll, _note ]];
    ((NSBox *)all.views[2]).boxType = NSBoxSeparator;
    all.orientation = NSUserInterfaceLayoutOrientationVertical;
    all.alignment = NSLayoutAttributeLeading;
    all.spacing = 14;
    all.edgeInsets = NSEdgeInsetsMake(20, 24, 20, 24);
    for (NSView *v in all.views) [v.widthAnchor constraintEqualToConstant:inside].active = YES;
    all.translatesAutoresizingMaskIntoConstraints = NO;

    NSView *main = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, width, 420)];
    [main addSubview:all];
    [NSLayoutConstraint activateConstraints:@[
        [all.topAnchor constraintEqualToAnchor:main.topAnchor],
        [all.centerXAnchor constraintEqualToAnchor:main.centerXAnchor],
        [all.widthAnchor constraintEqualToConstant:width],
    ]];
    self.mainView = main;
    [self show:nil first:YES];
    [self mainViewDidLoad];
    return main;
}

- (void)willSelect {
    [self refresh];
    __weak typeof(self) me = self;
    _timer = [NSTimer scheduledTimerWithTimeInterval:2 repeats:YES block:^(NSTimer *t) { [me refresh]; }];
}

- (void)didUnselect {
    [_timer invalidate];
    _timer = nil;
}

- (void)refresh { if (!_asking) [self ask:@"GET" path:@"/status"]; }

- (void)ask:(NSString *)method path:(NSString *)path {
    _asking = YES;
    dispatch_async(_queue, ^{
        NSDictionary *said = Ask(method, path);
        dispatch_async(dispatch_get_main_queue(), ^{
            self->_asking = NO;
            [self show:said first:NO];
        });
    });
}

- (void)press:(id)sender {
    _button.enabled = NO;
    [self ask:@"POST" path:_install ? @"/install" : @"/check"];
}

- (void)turn:(id)sender {
    [self ask:@"POST" path:_auto.state == NSControlStateValueOn ? @"/auto?on=1" : @"/auto?on=0"];
}

static NSString *Text(NSDictionary *d, NSString *key) {
    return [d[key] isKindOfClass:NSString.class] ? d[key] : @"";
}

static NSString *Ago(NSTimeInterval then) {
    if (then <= 0) return @"Not checked yet since the PC started";
    if (NSDate.date.timeIntervalSince1970 - then < 60) return @"Checked just now";
    NSRelativeDateTimeFormatter *f = [NSRelativeDateTimeFormatter new];
    f.locale = [NSLocale localeWithLocaleIdentifier:@"en"];
    return [@"Checked " stringByAppendingString:[f localizedStringForDate:[NSDate dateWithTimeIntervalSince1970:then] relativeToDate:NSDate.date]];
}

- (void)show:(NSDictionary *)d first:(BOOL)first {
    NSString *phase = Text(d, @"phase"), *error = Text(d, @"error"), *restart = Text(d, @"restart");
    NSString *installed = Text(d, @"installed");
    BOOL working = d && ![phase isEqual:@"idle"], installing = [phase isEqual:@"installing"];
    BOOL newer = [d[@"newer"] boolValue];
    NSMutableArray *notes = [NSMutableArray array];

    if (first) {
        _title.stringValue = @"Asking your PC…";
        _detail.stringValue = @"";
    } else if (!d) {
        _title.stringValue = @"Your PC isn’t answering";
        _detail.stringValue = @"Run ./mac updates in your PC’s Linux, in the macos-on-pc folder. This tab then finds it by itself.";
    } else if (installing) {
        _title.stringValue = @"Installing an update…";
        _detail.stringValue = Text(d, @"line").length ? Text(d, @"line") : @"You can keep using your Mac.";
    } else if (working) {
        _title.stringValue = @"Checking for updates…";
        _detail.stringValue = @"";
    } else {
        double checked = [d[@"checked"] doubleValue];
        if (error.length) _title.stringValue = @"Something went wrong";
        else if (restart.length) _title.stringValue = @"Update installed";
        else if (newer) _title.stringValue = @"An update is available";
        else _title.stringValue = checked > 0 ? @"Up to date" : @"No check yet";
        if (error.length) _detail.stringValue = error;
        else if ([restart isEqual:@"pc"]) _detail.stringValue = @"Choose Restart in the Apple menu to use it.";
        else if (restart.length) _detail.stringValue = @"Shut this Mac down and start it again from Linux to use it.";
        else _detail.stringValue = [NSString stringWithFormat:@"%@%@", Ago(checked), installed.length ? [@" · Version " stringByAppendingString:installed] : @""];
    }
    if (installing) [notes addObject:@"This can take a while. It uses the PC’s spare time, and starts again next time if you turn the PC off."];
    if ([d[@"linux_step"] boolValue])
        [notes addObject:@"The macOS entry in your PC’s boot menu has an update that needs your Linux password. In Linux, run ./mac dualboot --yes in the macos-on-pc folder."];
    NSString *mine = [self.bundle objectForInfoDictionaryKey:@"CFBundleVersion"], *theirs = Text(d, @"tab");
    if (theirs.length && ![theirs isEqual:mine])
        [notes addObject:@"There is a newer version of this tab. In Terminal, run: curl -s 10.0.2.2:8137/mac | sh"];
    [notes addObject:@"These are updates of what runs macOS on your PC, not of macOS itself."];

    _install = newer && !working && !restart.length;
    if (error.length && newer) _install = YES;
    _button.title = _install ? (error.length ? @"Try Again" : @"Update Now") : @"Check Now";
    _button.enabled = d && !working;
    _bar.hidden = !working && !first;
    if (_bar.hidden) [_bar stopAnimation:nil]; else [_bar startAnimation:nil];
    _auto.enabled = d != nil;
    if (d) _auto.state = [d[@"auto"] boolValue] ? NSControlStateValueOn : NSControlStateValueOff;
    NSArray *changes = [d[@"changes"] isKindOfClass:NSArray.class] ? d[@"changes"] : @[];
    _listTitle.hidden = _scroll.hidden = changes.count == 0;
    NSString *list = changes.count ? [@"•  " stringByAppendingString:[changes componentsJoinedByString:@"\n•  "]] : @"";
    if (![_list.string isEqual:list]) _list.string = list;
    _note.stringValue = [notes componentsJoinedByString:@"\n\n"];
}
@end
