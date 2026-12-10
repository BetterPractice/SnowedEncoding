@testable import Snowed

/// An encoder that omits the Document Header (spec §7.3), for tests about something else.
func headerlessEncoder(target: SnowedEncoder.Target = .v0_4) -> SnowedEncoder {
    let encoder = SnowedEncoder()
    encoder.target = target
    encoder.suppressDocumentHeader = true
    return encoder
}
