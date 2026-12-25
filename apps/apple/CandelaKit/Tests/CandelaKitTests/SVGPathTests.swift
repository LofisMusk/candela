import SwiftUI
import Testing
@testable import CandelaKit

struct SVGPathTests {
    @Test func linesAbsoluteAndRelative() {
        let r = SVGPath.parse("m12 15 4 4").boundingRect
        #expect(r == CGRect(x: 12, y: 15, width: 4, height: 4))
        let box = SVGPath.parse("M2 2H10V6h-8z").boundingRect
        #expect(box == CGRect(x: 2, y: 2, width: 8, height: 4))
    }

    @Test func arcsGrowToFitAndFollowTheSweep() {
        // a half circle of radius 5 drawn from a radius of 1 that is too small
        let up = SVGPath.parse("M0 10A1 1 0 0 1 10 10").boundingRect
        #expect(abs(up.minY - 5) < 0.01 && abs(up.maxY - 10) < 0.01)
        let down = SVGPath.parse("M0 10A1 1 0 0 0 10 10").boundingRect
        #expect(abs(down.maxY - 15) < 0.01)
        // flags may touch the numbers after them, as Lucide writes them
        let tight = SVGPath.parse("M0 10a5 5 0 0 1 10 0").boundingRect
        #expect(abs(tight.minY - 5) < 0.01)
    }

    @Test func theMagnetStaysOnItsGrid() {
        for d in LucideGlyph.magnet.paths {
            let r = SVGPath.parse(d).boundingRect
            #expect(r.minX >= 1 && r.maxX <= 23 && r.minY >= 1 && r.maxY <= 23, "\(d): \(r)")
            #expect(r.width > 3)
        }
    }
}
