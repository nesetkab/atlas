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
let glow = CGGradient(colorsSpace: space, colors: [color(0xC9A15F, 0.16), color(0xC9A15F, 0)] as CFArray, locations: [0, 1])!
ctx.drawRadialGradient(glow, startCenter: CGPoint(x: 512, y: 420), startRadius: 0, endCenter: CGPoint(x: 512, y: 420), endRadius: 400, options: [])
ctx.restoreGState()

ctx.addPath(CGPath(roundedRect: body.insetBy(dx: 1.5, dy: 1.5), cornerWidth: 185, cornerHeight: 185, transform: nil))
ctx.setStrokeColor(color(0xFFFFFF, 0.07))
ctx.setLineWidth(3)
ctx.strokePath()

let center = CGPoint(x: 512, y: 372)
let radius = 218.0
let tilt = -22.0
var parts: [CGPath] = []

func ring(_ rx: CGFloat, _ ry: CGFloat, _ angle: CGFloat, _ width: CGFloat) {
    var t = CGAffineTransform(translationX: center.x, y: center.y).rotated(by: angle * .pi / 180)
    let ellipse = CGPath(ellipseIn: CGRect(x: -rx, y: -ry, width: rx * 2, height: ry * 2), transform: &t)
    parts.append(ellipse.copy(strokingWithWidth: width, lineCap: .butt, lineJoin: .miter, miterLimit: 10))
}

ring(radius, radius, 0, 28)
ring(radius - 14, 62, tilt, 14)
ring(radius - 14, 104, tilt + 26, 22)
ring(70, radius - 14, tilt, 12)

let axisAngle = (tilt - 90) * .pi / 180
let dir = CGPoint(x: cos(axisAngle), y: sin(axisAngle))
let reach = radius + 34
let tip = CGPoint(x: center.x + dir.x * reach, y: center.y + dir.y * reach)
let axis = CGMutablePath()
axis.move(to: CGPoint(x: center.x - dir.x * (radius - 14), y: center.y - dir.y * (radius - 14)))
axis.addLine(to: tip)
parts.append(axis.copy(strokingWithWidth: 12, lineCap: .round, lineJoin: .round, miterLimit: 10))
let star = CGMutablePath()
for i in 0..<8 {
    let a = CGFloat(i) * .pi / 4 - .pi / 2
    let r: CGFloat = i % 2 == 0 ? 26 : 8
    let p = CGPoint(x: tip.x + cos(a) * r, y: tip.y + sin(a) * r)
    if i == 0 { star.move(to: p) } else { star.addLine(to: p) }
}
star.closeSubpath()
parts.append(star)

func poly(_ pts: [(CGFloat, CGFloat)]) {
    let path = CGMutablePath()
    path.addLines(between: pts.map { CGPoint(x: $0.0, y: $0.1) })
    path.closeSubpath()
    parts.append(path)
}

func mirrored(_ pts: [(CGFloat, CGFloat)]) -> [(CGFloat, CGFloat)] {
    pts.map { (1024 - $0.0, $0.1) }
}

parts.append(CGPath(ellipseIn: CGRect(x: 512 - 25, y: 600, width: 50, height: 56), transform: nil))
let arm: [(CGFloat, CGFloat)] = [(486, 664), (452, 650), (414, 628), (376, 586), (350, 536), (382, 524), (406, 566), (436, 600), (474, 624), (498, 640)]
poly(arm)
poly(mirrored(arm))
poly([
    (446, 636), (578, 636), (572, 690), (548, 742), (542, 776),
    (482, 776), (476, 742), (452, 690),
])
let leftLeg: [(CGFloat, CGFloat)] = [(482, 764), (514, 764), (512, 790), (488, 834), (474, 872), (438, 872), (456, 828)]
let rightLeg: [(CGFloat, CGFloat)] = [(510, 764), (542, 764), (556, 792), (596, 824), (602, 872), (568, 872), (566, 842), (522, 806)]
poly(leftLeg)
poly(rightLeg)
parts.append(CGPath(roundedRect: CGRect(x: 396, y: 878, width: 232, height: 14), cornerWidth: 3, cornerHeight: 3, transform: nil))

func fillParts() {
    for p in parts {
        ctx.addPath(p)
        ctx.fillPath()
    }
}

ctx.saveGState()
ctx.addPath(shape)
ctx.clip()
ctx.setShadow(offset: CGSize(width: 0, height: 10), blur: 24, color: color(0x000000, 0.45))
ctx.beginTransparencyLayer(auxiliaryInfo: nil)
ctx.setFillColor(color(0xA98549))
fillParts()
ctx.endTransparencyLayer()
ctx.restoreGState()

ctx.saveGState()
ctx.beginTransparencyLayer(auxiliaryInfo: nil)
ctx.setFillColor(color(0xFFFFFF))
fillParts()
ctx.setBlendMode(.sourceIn)
let bronze = CGGradient(
    colorsSpace: space,
    colors: [color(0xF1D9A4), color(0xCFA968), color(0x9B7640), color(0x6E5230)] as CFArray,
    locations: [0, 0.35, 0.72, 1]
)!
ctx.drawLinearGradient(bronze, start: CGPoint(x: 330, y: 130), end: CGPoint(x: 700, y: 900), options: [])
ctx.endTransparencyLayer()
ctx.restoreGState()

let image = ctx.makeImage()!
let rep = NSBitmapImageRep(cgImage: image)
try! rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: out))
