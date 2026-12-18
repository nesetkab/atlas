import AppKit

let size = 1024.0
let out = CommandLine.arguments.count > 1 ? CommandLine.arguments[1] : "icon.png"

func color(_ hex: UInt32, _ alpha: CGFloat = 1) -> CGColor {
    CGColor(
        srgbRed: CGFloat((hex >> 16) & 0xff) / 255,
        green: CGFloat((hex >> 8) & 0xff) / 255,
        blue: CGFloat(hex & 0xff) / 255,
        alpha: alpha
    )
}

let space = CGColorSpace(name: CGColorSpace.sRGB)!
let ctx = CGContext(
    data: nil, width: Int(size), height: Int(size), bitsPerComponent: 8, bytesPerRow: 0,
    space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
)!
ctx.translateBy(x: 0, y: size)
ctx.scaleBy(x: 1, y: -1)

let body = CGRect(x: 100, y: 92, width: 824, height: 824)
let shape = CGPath(roundedRect: body, cornerWidth: 186, cornerHeight: 186, transform: nil)

ctx.saveGState()
ctx.setShadow(offset: CGSize(width: 0, height: -12), blur: 28, color: color(0x000000, 0.32))
ctx.addPath(shape)
ctx.setFillColor(color(0x16171B))
ctx.fillPath()
ctx.restoreGState()

ctx.saveGState()
ctx.addPath(shape)
ctx.clip()
let gradient = CGGradient(colorsSpace: space, colors: [color(0x24262C), color(0x131417)] as CFArray, locations: [0, 1])!
ctx.drawLinearGradient(gradient, start: CGPoint(x: 512, y: body.minY), end: CGPoint(x: 512, y: body.maxY), options: [])
ctx.restoreGState()

ctx.addPath(CGPath(roundedRect: body.insetBy(dx: 1.5, dy: 1.5), cornerWidth: 185, cornerHeight: 185, transform: nil))
ctx.setStrokeColor(color(0xFFFFFF, 0.07))
ctx.setLineWidth(3)
ctx.strokePath()

let apex = CGPoint(x: 512, y: 282)
let slope = (742.0 - 282.0) / (512.0 - 318.0)
let left = CGPoint(x: 512 - (800 - 282) / slope, y: 800)
let right = CGPoint(x: 512 + (800 - 282) / slope, y: 800)
ctx.saveGState()
ctx.clip(to: CGRect(x: 0, y: 0, width: size, height: 742))
ctx.setStrokeColor(color(0xF2EFE8))
ctx.setLineWidth(70)
ctx.setLineJoin(.miter)
ctx.setMiterLimit(10)
ctx.setLineCap(.butt)
ctx.move(to: left)
ctx.addLine(to: apex)
ctx.addLine(to: right)
ctx.strokePath()
ctx.restoreGState()

let barY = 590.0
ctx.setStrokeColor(color(0xFF5A1F))
ctx.setLineWidth(38)
ctx.setLineCap(.butt)
ctx.move(to: CGPoint(x: 268, y: barY))
ctx.addLine(to: CGPoint(x: 756, y: barY))
ctx.strokePath()

let image = ctx.makeImage()!
let rep = NSBitmapImageRep(cgImage: image)
try! rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: out))
