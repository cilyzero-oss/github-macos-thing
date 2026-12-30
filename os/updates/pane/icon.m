// Draws the tab's icon: icon OUT.png
#import <AppKit/AppKit.h>
int main(int argc, char **argv) {
    @autoreleasepool {
        const CGFloat n = 256;
        NSBitmapImageRep *rep = [[NSBitmapImageRep alloc] initWithBitmapDataPlanes:NULL pixelsWide:n pixelsHigh:n bitsPerSample:8
            samplesPerPixel:4 hasAlpha:YES isPlanar:NO colorSpaceName:NSDeviceRGBColorSpace bytesPerRow:0 bitsPerPixel:0];
        NSGraphicsContext.currentContext = [NSGraphicsContext graphicsContextWithBitmapImageRep:rep];
        NSBezierPath *back = [NSBezierPath bezierPathWithRoundedRect:NSMakeRect(12, 12, n - 24, n - 24) xRadius:54 yRadius:54];
        [[[NSGradient alloc] initWithStartingColor:[NSColor colorWithSRGBRed:0.10 green:0.42 blue:0.80 alpha:1]
                                       endingColor:[NSColor colorWithSRGBRed:0.24 green:0.70 blue:0.95 alpha:1]] drawInBezierPath:back angle:90];
        NSImageSymbolConfiguration *c = [[NSImageSymbolConfiguration configurationWithPointSize:120 weight:NSFontWeightSemibold]
            configurationByApplyingConfiguration:[NSImageSymbolConfiguration configurationWithPaletteColors:@[ NSColor.whiteColor ]]];
        NSImage *s = [[NSImage imageWithSystemSymbolName:@"arrow.down.circle" accessibilityDescription:nil] imageWithSymbolConfiguration:c];
        NSSize z = s.size;
        [s drawInRect:NSMakeRect((n - z.width) / 2, (n - z.height) / 2, z.width, z.height)];
        [NSGraphicsContext.currentContext flushGraphics];
        return argc == 2 && [[rep representationUsingType:NSBitmapImageFileTypePNG properties:@{}] writeToFile:@(argv[1]) atomically:YES] ? 0 : 1;
    }
}
