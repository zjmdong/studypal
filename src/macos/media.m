#import <AppKit/AppKit.h>
#import <AVFoundation/AVFoundation.h>
#import <PDFKit/PDFKit.h>

static char *json(id value) {
    NSData *data = [NSJSONSerialization dataWithJSONObject:value options:0 error:nil];
    if (!data) return NULL;
    return strndup(data.bytes, data.length);
}

void sp_free(void *p) { free(p); }

char *sp_devices(void) {
    @autoreleasepool {
        NSMutableArray *types = [NSMutableArray arrayWithObjects:AVCaptureDeviceTypeBuiltInWideAngleCamera, AVCaptureDeviceTypeDeskViewCamera, nil];
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wunguarded-availability-new"
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
        NSOperatingSystemVersion macos14 = {14, 0, 0};
        if ([[NSProcessInfo processInfo] isOperatingSystemAtLeastVersion:macos14] &&
            &AVCaptureDeviceTypeExternal != NULL &&
            &AVCaptureDeviceTypeContinuityCamera != NULL) {
            [types addObjectsFromArray:@[AVCaptureDeviceTypeExternal, AVCaptureDeviceTypeContinuityCamera]];
        } else {
            [types addObject:AVCaptureDeviceTypeExternalUnknown];
        }
#pragma clang diagnostic pop
        AVCaptureDeviceDiscoverySession *discovery = [AVCaptureDeviceDiscoverySession discoverySessionWithDeviceTypes:types mediaType:AVMediaTypeVideo position:AVCaptureDevicePositionUnspecified];
        NSMutableArray *devices = [NSMutableArray array];
        for (AVCaptureDevice *device in discovery.devices)
            [devices addObject:@{@"id":device.uniqueID, @"name":device.localizedName}];
        return json(devices);
    }
}

bool sp_permission(bool camera, bool request) {
    @autoreleasepool {
        AVMediaType media = camera ? AVMediaTypeVideo : AVMediaTypeAudio;
        AVAuthorizationStatus status = [AVCaptureDevice authorizationStatusForMediaType:media];
        if (status == AVAuthorizationStatusNotDetermined && request) {
            dispatch_semaphore_t done = dispatch_semaphore_create(0);
            [AVCaptureDevice requestAccessForMediaType:media completionHandler:^(BOOL granted) {
                (void)granted;
                dispatch_semaphore_signal(done);
            }];
            dispatch_semaphore_wait(done, DISPATCH_TIME_FOREVER);
            status = [AVCaptureDevice authorizationStatusForMediaType:media];
        }
        return status == AVAuthorizationStatusAuthorized;
    }
}

@interface SPCamera : NSObject <AVCaptureVideoDataOutputSampleBufferDelegate> {
@public
    CVPixelBufferRef latest;
}
@property(nonatomic,strong) AVCaptureSession *session;
@property(nonatomic,strong) NSCondition *ready;
@end

@implementation SPCamera
- (void)captureOutput:(AVCaptureOutput *)output didOutputSampleBuffer:(CMSampleBufferRef)sample fromConnection:(AVCaptureConnection *)connection {
    CVPixelBufferRef image = CMSampleBufferGetImageBuffer(sample);
    if (!image) return;
    [self.ready lock];
    if (latest) CVPixelBufferRelease(latest);
    latest = CVPixelBufferRetain(image);
    [self.ready signal];
    [self.ready unlock];
}
- (void)dealloc { if (latest) CVPixelBufferRelease(latest); }
@end

char *sp_modes(const char *uniqueID) {
    @autoreleasepool {
        AVCaptureDevice *device = [AVCaptureDevice deviceWithUniqueID:[NSString stringWithUTF8String:uniqueID]];
        if (!device) return NULL;
        NSMutableArray *modes = [NSMutableArray array];
        for (AVCaptureDeviceFormat *format in device.formats) {
            CMVideoDimensions size = CMVideoFormatDescriptionGetDimensions(format.formatDescription);
            double fps = 0;
            for (AVFrameRateRange *range in format.videoSupportedFrameRateRanges) fps = fmax(fps, range.maxFrameRate);
            [modes addObject:@[@(size.width), @(size.height), @(fps)]];
        }
        return json(modes);
    }
}

// Selects a size at up to 30 fps. The caller holds the device lock.
static BOOL use_size(AVCaptureDevice *device, int width, int height) {
    AVCaptureDeviceFormat *best = nil;
    AVFrameRateRange *rate = nil;
    for (AVCaptureDeviceFormat *format in device.formats) {
        CMVideoDimensions size = CMVideoFormatDescriptionGetDimensions(format.formatDescription);
        if (size.width != width || size.height != height) continue;
        for (AVFrameRateRange *range in format.videoSupportedFrameRateRanges)
            if (!rate || fmin(range.maxFrameRate, 30) > fmin(rate.maxFrameRate, 30)) {
                best = format;
                rate = range;
            }
    }
    if (!best) return NO;
    @try {
        device.activeFormat = best;
        BOOL thirty = rate.minFrameRate <= 30 && rate.maxFrameRate >= 30;
        device.activeVideoMinFrameDuration = thirty ? CMTimeMake(1, 30) : rate.minFrameDuration;
    } @catch (NSException *error) {
        NSLog(@"Camera mode %dx%d: %@", width, height, error.reason);
    }
    return YES;
}

// A zero size keeps the 1080p preset.
void *sp_open(const char *uniqueID, int width, int height) {
    @autoreleasepool {
        AVCaptureDevice *device = [AVCaptureDevice deviceWithUniqueID:[NSString stringWithUTF8String:uniqueID]];
        if (!device) return NULL;
        AVCaptureDeviceInput *input = [AVCaptureDeviceInput deviceInputWithDevice:device error:nil];
        SPCamera *camera = [SPCamera new];
        camera.session = [AVCaptureSession new];
        camera.ready = [NSCondition new];
        if (!input || ![camera.session canAddInput:input]) return NULL;
        [camera.session addInput:input];
        // The session replaces the format when it starts unless the device stays locked until then.
        BOOL locked = width > 0 && [device lockForConfiguration:nil];
        BOOL sized = locked && use_size(device, width, height);
        if (!sized && [camera.session canSetSessionPreset:AVCaptureSessionPreset1920x1080])
            camera.session.sessionPreset = AVCaptureSessionPreset1920x1080;
        AVCaptureVideoDataOutput *out = [AVCaptureVideoDataOutput new];
        out.alwaysDiscardsLateVideoFrames = YES;
        out.videoSettings = @{(id)kCVPixelBufferPixelFormatTypeKey:@(kCVPixelFormatType_32BGRA)};
        if (![camera.session canAddOutput:out]) {
            if (locked) [device unlockForConfiguration];
            return NULL;
        }
        [camera.session addOutput:out];
        [out setSampleBufferDelegate:camera queue:dispatch_queue_create("com.studypal.camera", DISPATCH_QUEUE_SERIAL)];
        [camera.session startRunning];
        if (locked) [device unlockForConfiguration];
        if (!camera.session.running) {
            [out setSampleBufferDelegate:nil queue:NULL];
            return NULL;
        }
        return (__bridge_retained void *)camera;
    }
}

uint8_t *sp_read(void *handle, int *width, int *height) {
    @autoreleasepool {
        SPCamera *camera = (__bridge SPCamera *)handle;
        [camera.ready lock];
        NSDate *deadline = [NSDate dateWithTimeIntervalSinceNow:4];
        while (!camera->latest && [camera.ready waitUntilDate:deadline]) {}
        CVPixelBufferRef image = camera->latest;
        camera->latest = NULL;
        [camera.ready unlock];
        if (!image) return NULL;
        if (CVPixelBufferLockBaseAddress(image, kCVPixelBufferLock_ReadOnly) != kCVReturnSuccess) {
            CVPixelBufferRelease(image);
            return NULL;
        }
        size_t w = CVPixelBufferGetWidth(image), h = CVPixelBufferGetHeight(image);
        size_t stride = CVPixelBufferGetBytesPerRow(image);
        const uint8_t *source = CVPixelBufferGetBaseAddress(image);
        uint8_t *bytes = (w && h && w <= 16384 && h <= 16384 && stride >= w*4 && source) ? malloc(w*h*4) : NULL;
        if (bytes) {
            for (size_t y = 0; y < h; ++y) memcpy(bytes+y*w*4, source+y*stride, w*4);
            *width = (int)w;
            *height = (int)h;
        }
        CVPixelBufferUnlockBaseAddress(image, kCVPixelBufferLock_ReadOnly);
        CVPixelBufferRelease(image);
        return bytes;
    }
}

void sp_close(void *handle) {
    @autoreleasepool {
        SPCamera *camera = (__bridge_transfer SPCamera *)handle;
        [camera.session stopRunning];
        for (AVCaptureVideoDataOutput *output in camera.session.outputs)
            [output setSampleBufferDelegate:nil queue:NULL];
    }
}

char *sp_pdf(const uint8_t *bytes, size_t len, const uint32_t *numbers, size_t count) {
    @autoreleasepool {
        PDFDocument *document = [[PDFDocument alloc] initWithData:[NSData dataWithBytes:bytes length:len]];
        if (!document || [document isLocked]) return NULL;
        NSMutableArray *pages = [NSMutableArray array];
        for (size_t k=0; k<count; ++k) @autoreleasepool {
            if (numbers[k] == 0 || numbers[k] > document.pageCount) return NULL;
            NSUInteger i=numbers[k]-1;
            CGPDFPageRef page = [document pageAtIndex:i].pageRef;
            if (!page) return NULL;
            CGRect box = CGPDFPageGetBoxRect(page,kCGPDFCropBox);
            int rotation = ((CGPDFPageGetRotationAngle(page) % 360) + 360) % 360;
            BOOL sideways = rotation % 180 != 0;
            double w = sideways ? box.size.height : box.size.width;
            double h = sideways ? box.size.width : box.size.height;
            if (!isfinite(w) || !isfinite(h) || w<=0 || h<=0) return strdup("PDF 页面尺寸无效");
            // Same limits as the Windows renderer.
            double scale = fmin(1.5, 1400.0 / fmax(w,h));
            NSInteger width = MAX(1,lround(w*scale)), height = MAX(1,lround(h*scale));
            NSBitmapImageRep *bitmap = [[NSBitmapImageRep alloc] initWithBitmapDataPlanes:NULL pixelsWide:width pixelsHigh:height bitsPerSample:8 samplesPerPixel:4 hasAlpha:YES isPlanar:NO colorSpaceName:NSDeviceRGBColorSpace bytesPerRow:0 bitsPerPixel:0];
            CGContextRef ctx = [NSGraphicsContext graphicsContextWithBitmapImageRep:bitmap].CGContext;
            if (!ctx) return NULL;
            CGRect target = CGRectMake(0,0,width,height);
            CGContextSetRGBFillColor(ctx,1,1,1,1);
            CGContextFillRect(ctx,target);
            // CGPDFPageGetDrawingTransform never scales up, which would leave small pages
            // floating in a white margin. Map the crop box to the full bitmap explicitly.
            // The last CTM call applies first: move the crop box to the origin, apply the
            // page's clockwise /Rotate, then scale to the bitmap.
            double pw = box.size.width, ph = box.size.height;
            CGContextScaleCTM(ctx, width / w, height / h);
            switch (rotation) {
                case 90: CGContextTranslateCTM(ctx, 0, pw); CGContextRotateCTM(ctx, -M_PI_2); break;
                case 180: CGContextTranslateCTM(ctx, pw, ph); CGContextRotateCTM(ctx, M_PI); break;
                case 270: CGContextTranslateCTM(ctx, ph, 0); CGContextRotateCTM(ctx, M_PI_2); break;
            }
            CGContextTranslateCTM(ctx, -box.origin.x, -box.origin.y);
            CGContextClipToRect(ctx, box);
            CGContextDrawPDFPage(ctx,page);
            CGContextFlush(ctx);
            NSData *jpeg = [bitmap representationUsingType:NSBitmapImageFileTypeJPEG properties:@{NSImageCompressionFactor:@0.9}];
            if (!jpeg) return NULL;
            [pages addObject:[@"data:image/jpeg;base64," stringByAppendingString:[jpeg base64EncodedStringWithOptions:0]]];
        }
        return json(pages);
    }
}
