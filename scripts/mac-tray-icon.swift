// Mac 菜单栏模板图标：把 src-tauri/icons/tray-template.svg 渲染成 36×36 的 tray-template.png。
// 托盘库在 Mac 上把图标定成 18 点高，36px 正好是 2 倍屏的清晰度。改了 SVG 后在仓库根目录运行：
//   swift scripts/mac-tray-icon.swift
// 只用系统自带的 AppKit（NSImage 能直接读 SVG），不装别的东西。
import AppKit

let svg = "src-tauri/icons/tray-template.svg"
let png = "src-tauri/icons/tray-template.png"
let side = 36

guard let image = NSImage(contentsOf: URL(fileURLWithPath: svg)) else { fatalError("读不到 \(svg)") }
let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: side, pixelsHigh: side, bitsPerSample: 8, samplesPerPixel: 4,
                           hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
NSGraphicsContext.saveGraphicsState()
NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
NSGraphicsContext.current!.imageInterpolation = .high
image.draw(in: NSRect(x: 0, y: 0, width: side, height: side), from: .zero, operation: .copy, fraction: 1)
NSGraphicsContext.restoreGraphicsState()
try rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: png))
print("已写 \(png)（\(side)×\(side)）")
