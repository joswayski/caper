#import <Foundation/Foundation.h>

NS_ASSUME_NONNULL_BEGIN

@interface CaperAudioRoute : NSObject
@property(nonatomic, copy, readonly) NSString *uid;
@property(nonatomic, copy, readonly) NSString *name;
- (instancetype)initWithUID:(NSString *)uid name:(NSString *)name;
@end

@interface CaperAudioComparison : NSObject
@property(nonatomic, copy, readonly) NSData *natural;
@property(nonatomic, copy, readonly) NSData *enhanced;
@property(nonatomic, readonly) double sampleRate;
- (instancetype)initWithNatural:(NSData *)natural enhanced:(NSData *)enhanced;
- (instancetype)initWithNatural:(NSData *)natural enhanced:(NSData *)enhanced sampleRate:(double)sampleRate;
@end

/// Local numeric counters only; no device IDs, routes, SDP or audio samples.
@interface CaperAudioProcessingReport : NSObject
@property(nonatomic, readonly) NSInteger mode;
@property(nonatomic, readonly) uint64_t processedHops;
@property(nonatomic, readonly) double meanProcessingMs;
@property(nonatomic, readonly) double maxProcessingMs;
@property(nonatomic, readonly) double queuedInputMs;
@end

/// Independent per-call CoreAudio routes. An empty UID follows the current system default.
@interface CaperMacAudioDevice : NSObject
@property(nonatomic, copy, readonly) NSString *inputUID;
@property(nonatomic, copy, readonly) NSString *outputUID;
@property(nonatomic, readonly) uint32_t resolvedOutputDeviceID;
@property(nonatomic, assign) NSInteger inputGain; // 0...200; processed before WebRTC's encoder
@property(nonatomic, assign) NSInteger processingStrength; // 0...100
/// Synchronous gate on PCM delivered to WebRTC. Local comparison retains
/// denoised natural PCM and the same stream with the live contour applied.
@property(nonatomic, assign) BOOL publicationEnabled;
+ (NSArray<CaperAudioRoute *> *)inputRoutes;
+ (NSArray<CaperAudioRoute *> *)outputRoutes;
/// The UID of the device the system default input (YES) or output is now.
+ (nullable NSString *)defaultRouteUID:(BOOL)input;
- (BOOL)selectInputUID:(NSString *)uid;
- (BOOL)selectOutputUID:(NSString *)uid;
/// Called on the main queue when the device list changed (NO), or when capture
/// could not follow a new system default input (YES).
@property(atomic, copy, nullable) void (^inputRoutesChanged)(BOOL reopenFailed);
/// For a call whose input was lost: starts capture again on the selected input,
/// or the system default when that one is gone. NO when none can be opened.
- (BOOL)reopenLostInput;
- (BOOL)beginComparison;
- (nullable CaperAudioComparison *)endComparison;
@property(nonatomic, readonly) BOOL isComparing;
/// RMS (0...1) of the latest natural comparison chunk, for the local input meter.
@property(nonatomic, readonly) float comparisonLevel;
/// Warm the bundled DPDFNet model before starting capture. Never call on HAL.
- (BOOL)prepareDenoise;
/// Free the denoiser worker and model when no call or comparison is using it.
- (void)releaseIdleDenoise;
@property(nonatomic, readonly) BOOL denoiseFailed;
@property(nonatomic, readonly) NSInteger denoiseMode;
@property(nonatomic, readonly, nullable) CaperAudioProcessingReport *audioProcessingReport;
/// Test-only synthetic I/O through the production capture/ADM callback; never opens CoreAudio.
+ (instancetype)syntheticTestDevice;
@property(nonatomic, readonly) BOOL syntheticRecordingActive;
@property(nonatomic, readonly) BOOL syntheticPlayoutActive;
@property(nonatomic, readonly) NSInteger syntheticLastPublishedPeak;
- (BOOL)injectSyntheticPCM:(NSData *)pcm;
- (nullable NSData *)pullSyntheticPlayoutFrames:(uint32_t)frames;
@end

NS_ASSUME_NONNULL_END
