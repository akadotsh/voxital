#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>
#import <Carbon/Carbon.h>
#import <unistd.h>

int voxital_front_app(void) {
    @autoreleasepool {
        return NSWorkspace.sharedWorkspace.frontmostApplication.processIdentifier;
    }
}

// Return a static diagnostic if the caller should print the transcript instead.
const char *voxital_paste(int target, const unsigned char *bytes, size_t length) {
    @autoreleasepool {
        if (target <= 0 || target != voxital_front_app())
            return "The focused app changed.";
        if (IsSecureEventInputEnabled())
            return "Secure Keyboard Entry is enabled.";
        if (!CGPreflightPostEventAccess())
            return "Allow Accessibility for your terminal in System Settings > Privacy & Security, then restart Voxital.";

        NSPasteboard *board = NSPasteboard.generalPasteboard;
        NSInteger original = board.changeCount;
        NSMutableArray *saved = [NSMutableArray array];
        for (NSPasteboardItem *item in board.pasteboardItems) {
            NSPasteboardItem *copy = [NSPasteboardItem new];
            BOOL hasData = NO;
            for (NSString *type in item.types) {
                NSData *data = [item dataForType:type];
                if (data && [copy setData:data forType:type])
                    hasData = YES;
            }
            if (hasData)
                [saved addObject:copy];
        }

        NSString *text = [[NSString alloc] initWithBytes:bytes length:length encoding:NSUTF8StringEncoding];
        if (!text || board.changeCount != original || target != voxital_front_app() || IsSecureEventInputEnabled())
            return "Clipboard or focus changed before paste.";

        CGEventRef down = CGEventCreateKeyboardEvent(NULL, kVK_ANSI_V, true);
        CGEventRef up = CGEventCreateKeyboardEvent(NULL, kVK_ANSI_V, false);
        const char *error = NULL;
        if (down && up) {
            [board clearContents];
            if (![board setString:text forType:NSPasteboardTypeString]) {
                error = "Could not write the transcript to the clipboard.";
            } else if (target != voxital_front_app() || IsSecureEventInputEnabled()) {
                error = "Focus changed before paste.";
            } else {
                NSInteger pasted = board.changeCount;
                CGEventSetFlags(down, kCGEventFlagMaskCommand);
                CGEventSetFlags(up, kCGEventFlagMaskCommand);
                CGEventPostToPid(target, down);
                CGEventPostToPid(target, up);
                usleep(250000);
                if (board.changeCount != pasted) goto done;
            }
            [board clearContents];
            if (saved.count && ![board writeObjects:saved])
                error = "Could not restore the previous clipboard.";
        } else {
            error = "Could not create the paste shortcut.";
        }
    done:
        if (down) CFRelease(down);
        if (up) CFRelease(up);
        return error;
    }
}
