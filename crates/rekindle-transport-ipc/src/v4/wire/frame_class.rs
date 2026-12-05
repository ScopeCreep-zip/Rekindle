//! FrameClass — first byte of decrypted payload (or Header for Data Lane).

/// A class byte no frame class has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnknownFrameClass(pub u8);

wire_enum! {
    /// The protocol role of a Frame, determined by the first byte after
    /// decryption (Control/Audit/Handoff) or the first byte of the
    /// Stream Header (Data Lane).
    FrameClass: UnknownFrameClass {
        Channel  = 0x01,
        Stream   = 0x02,
        Datagram = 0x03,
        Audit    = 0x04,
        Handoff  = 0x05,
    }
}
