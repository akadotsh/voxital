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
        while (dispatch_semaphore_wait(done, DISPATCH_TIME_NOW) != 0)
            CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.05, false);
    }
}
