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
ctx.setFillColor(color(0x141317))
ctx.fillPath()
ctx.restoreGState()

ctx.saveGState()
ctx.addPath(shape)
ctx.clip()
let bg = CGGradient(colorsSpace: space, colors: [color(0x23212A), color(0x111014)] as CFArray, locations: [0, 1])!
ctx.drawLinearGradient(bg, start: CGPoint(x: 512, y: body.minY), end: CGPoint(x: 512, y: body.maxY), options: [])
ctx.restoreGState()

ctx.addPath(CGPath(roundedRect: body.insetBy(dx: 1.5, dy: 1.5), cornerWidth: 185, cornerHeight: 185, transform: nil))
ctx.setStrokeColor(color(0xFFFFFF, 0.07))
ctx.setLineWidth(3)
ctx.strokePath()

let center = CGPoint(x: 512, y: 512)
let radius = 252.0
let tilt = -23.0
var parts: [CGPath] = []

func ring(_ rx: CGFloat, _ ry: CGFloat, _ angle: CGFloat, _ width: CGFloat) {
    var t = CGAffineTransform(translationX: center.x, y: center.y).rotated(by: angle * .pi / 180)
    let ellipse = CGPath(ellipseIn: CGRect(x: -rx, y: -ry, width: rx * 2, height: ry * 2), transform: &t)
    parts.append(ellipse.copy(strokingWithWidth: width, lineCap: .butt, lineJoin: .miter, miterLimit: 10))
}

ring(radius, radius, 0, 30)
ring(radius - 15, 70, tilt, 16)
ring(radius - 15, 122, tilt + 28, 26)
ring(80, radius - 15, tilt, 14)

let axisAngle = (tilt - 90) * .pi / 180
let dir = CGPoint(x: cos(axisAngle), y: sin(axisAngle))
let reach = radius + 44
let tip = CGPoint(x: center.x + dir.x * reach, y: center.y + dir.y * reach)
let tail = CGPoint(x: center.x - dir.x * reach, y: center.y - dir.y * reach)
let axis = CGMutablePath()
axis.move(to: tail)
axis.addLine(to: tip)
parts.append(axis.copy(strokingWithWidth: 14, lineCap: .round, lineJoin: .round, miterLimit: 10))
let star = CGMutablePath()
for i in 0..<8 {
    let a = CGFloat(i) * .pi / 4 - .pi / 2
    let r: CGFloat = i % 2 == 0 ? 30 : 9
    let p = CGPoint(x: tip.x + cos(a) * r, y: tip.y + sin(a) * r)
    if i == 0 { star.move(to: p) } else { star.addLine(to: p) }
}
star.closeSubpath()
parts.append(star)
parts.append(CGPath(ellipseIn: CGRect(x: center.x - 22, y: center.y - 22, width: 44, height: 44), transform: nil))

func fillParts() {
    for p in parts {
        ctx.addPath(p)
        ctx.fillPath()
    }
}

ctx.saveGState()
ctx.addPath(shape)
ctx.clip()
ctx.setShadow(offset: CGSize(width: 0, height: 10), blur: 26, color: color(0x000000, 0.5))
ctx.beginTransparencyLayer(auxiliaryInfo: nil)
ctx.setFillColor(color(0xFFFFFF))
fillParts()
ctx.endTransparencyLayer()
ctx.restoreGState()

ctx.saveGState()
ctx.beginTransparencyLayer(auxiliaryInfo: nil)
ctx.setFillColor(color(0xFFFFFF))
fillParts()
ctx.setBlendMode(.sourceIn)
let shade = CGGradient(
    colorsSpace: space,
    colors: [color(0xFFFFFF), color(0xF4F2F7), color(0xD9D6E0)] as CFArray,
    locations: [0, 0.55, 1]
)!
ctx.drawLinearGradient(shade, start: CGPoint(x: 300, y: 200), end: CGPoint(x: 720, y: 840), options: [])
ctx.endTransparencyLayer()
ctx.restoreGState()

let image = ctx.makeImage()!
let rep = NSBitmapImageRep(cgImage: image)
try! rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: out))
