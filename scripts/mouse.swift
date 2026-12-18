import CoreGraphics
import Foundation

let args = Array(CommandLine.arguments.dropFirst())
let nums = args.dropFirst().compactMap { Double($0) }

func post(_ type: CGEventType, _ x: Double, _ y: Double, _ button: CGMouseButton = .left, clicks: Int64 = 1) {
    let event = CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: CGPoint(x: x, y: y), mouseButton: button)
    event?.setIntegerValueField(.mouseEventClickState, value: clicks)
    event?.post(tap: .cghidEventTap)
}

switch args.first {
case "move":
    post(.mouseMoved, nums[0], nums[1])
case "click", "double":
    post(.mouseMoved, nums[0], nums[1]); usleep(80000)
    let n: Int64 = args.first == "double" ? 2 : 1
    for i in 1...n {
        post(.leftMouseDown, nums[0], nums[1], clicks: i); usleep(40000)
        post(.leftMouseUp, nums[0], nums[1], clicks: i); usleep(60000)
    }
case "right":
    post(.mouseMoved, nums[0], nums[1]); usleep(80000)
    post(.rightMouseDown, nums[0], nums[1], .right); usleep(40000)
    post(.rightMouseUp, nums[0], nums[1], .right)
case "drag":
    let (x0, y0, x1, y1) = (nums[0], nums[1], nums[2], nums[3])
    post(.mouseMoved, x0, y0); usleep(120000)
    post(.leftMouseDown, x0, y0); usleep(120000)
    for i in 1...24 {
        let f = Double(i) / 24
        post(.leftMouseDragged, x0 + (x1 - x0) * f, y0 + (y1 - y0) * f); usleep(16000)
    }
    usleep(100000)
    post(.leftMouseUp, x1, y1)
default:
    print("usage: mouse move|click|double|right x y | drag x0 y0 x1 y1  (global screen points, top-left origin)")
}
