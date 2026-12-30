#import <AVFoundation/AVFoundation.h>
#import <CoreFoundation/CoreFoundation.h>

int voxital_mic_status(void) {
    @autoreleasepool {
        return (int)[AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeAudio];
    }
}

void voxital_request_mic(void) {
    @autoreleasepool {
        dispatch_semaphore_t done = dispatch_semaphore_create(0);
        [AVCaptureDevice requestAccessForMediaType:AVMediaTypeAudio completionHandler:^(BOOL granted) {
            (void)granted;
            dispatch_semaphore_signal(done);
        }];
        for (int i = 0; i < 1200 && dispatch_semaphore_wait(done, DISPATCH_TIME_NOW) != 0; i++)
            CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.05, false);
    }
}
