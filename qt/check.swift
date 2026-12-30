import AVFoundation
import Foundation
let a = AVURLAsset(url: URL(fileURLWithPath: CommandLine.arguments[1]))
let t = a.tracks(withMediaType: .video)[0]
print("rate", t.nominalFrameRate, "size", t.naturalSize, "duration", CMTimeGetSeconds(a.duration), "playable", a.isPlayable, "readable", a.isReadable)
let r = try AVAssetReader(asset: a)
let o = AVAssetReaderTrackOutput(track: t, outputSettings: [kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32BGRA])
r.add(o); r.startReading()
var n = 0
while let s = o.copyNextSampleBuffer() {
  guard let b = CMSampleBufferGetImageBuffer(s) else { continue }
  CVPixelBufferLockBaseAddress(b, .readOnly)
  let w = CVPixelBufferGetWidth(b), h = CVPixelBufferGetHeight(b), row = CVPixelBufferGetBytesPerRow(b)
  let p = CVPixelBufferGetBaseAddress(b)!.assumingMemoryBound(to: UInt8.self)
  var sum = 0
  for y in stride(from: 0, to: h, by: 2) { for x in stride(from: 0, to: w, by: 2) { sum += Int(p[y * row + x * 4 + 3]) } }
  print("F", n, String(format: "%.3f", CMTimeGetSeconds(CMSampleBufferGetPresentationTimeStamp(s))), sum / 1000)
  CVPixelBufferUnlockBaseAddress(b, .readOnly)
  n += 1
}
print("frames", n, "status", r.status.rawValue, r.error.map { "\($0)" } ?? "")
