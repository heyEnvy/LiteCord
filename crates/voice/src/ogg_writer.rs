// LiteCord addition (not from Serein); MIT OR Apache-2.0 like the rest of the crate.
//! Writes the Ogg Opus file of a voice message (RFC 3533 pages, RFC 7845 headers): one
//! mono stream at 48 kHz. `ogg_opus.rs` reads them back.

/// Granule positions (48 kHz samples) one page spans at most: a second.
const PAGE_SAMPLES: u64 = 48_000;

const FIRST_PAGE: u8 = 2;
const LAST_PAGE: u8 = 4;

pub(crate) struct OggWriter {
    file: Vec<u8>,
    serial: u32,
    sequence: u32,
    /// The page being filled: its segment table, its packets and where it ends.
    segments: Vec<u8>,
    body: Vec<u8>,
    granule: u64,
    page_start: u64,
}

impl OggWriter {
    /// `pre_skip`: the encoder's warm-up, which players leave out.
    pub fn new(serial: u32, pre_skip: u16) -> Self {
        let mut writer = Self { file: Vec::new(), serial, sequence: 0, segments: Vec::new(), body: Vec::new(), granule: 0, page_start: 0 };
        let mut head = b"OpusHead".to_vec();
        // Version 1, one channel.
        head.extend_from_slice(&[1, 1]);
        head.extend_from_slice(&pre_skip.to_le_bytes());
        head.extend_from_slice(&48_000u32.to_le_bytes());
        // No output gain, channel mapping family 0.
        head.extend_from_slice(&[0, 0, 0]);
        writer.put(&head);
        writer.page(FIRST_PAGE);

        let vendor = opus2::version();
        let mut tags = b"OpusTags".to_vec();
        tags.extend_from_slice(&(vendor.len() as u32).to_le_bytes());
        tags.extend_from_slice(vendor.as_bytes());
        tags.extend_from_slice(&0u32.to_le_bytes());
        writer.put(&tags);
        writer.page(0);
        writer
    }

    /// Append an audio packet; `granule` is the stream's length in samples with it.
    pub fn packet(&mut self, packet: &[u8], granule: u64) {
        let full = self.segments.len() + packet.len() / 255 + 1 > 255;
        if !self.segments.is_empty() && (full || granule - self.page_start > PAGE_SAMPLES) {
            self.page(0);
        }
        self.put(packet);
        self.granule = granule;
    }

    /// The finished file. `granule`: where the sound ends; the rest of the last packet is
    /// padding.
    pub fn finish(mut self, granule: u64) -> Vec<u8> {
        self.granule = granule;
        self.page(LAST_PAGE);
        self.file
    }

    fn put(&mut self, packet: &[u8]) {
        // A packet's last segment is under 255 bytes, so one of a multiple of 255 ends
        // with an empty segment.
        self.segments.extend(std::iter::repeat_n(255, packet.len() / 255));
        self.segments.push((packet.len() % 255) as u8);
        self.body.extend_from_slice(packet);
    }

    fn page(&mut self, flags: u8) {
        let start = self.file.len();
        self.file.extend_from_slice(b"OggS\0");
        self.file.push(flags);
        self.file.extend_from_slice(&self.granule.to_le_bytes());
        self.file.extend_from_slice(&self.serial.to_le_bytes());
        self.file.extend_from_slice(&self.sequence.to_le_bytes());
        // The checksum is over the whole page with this field zero.
        self.file.extend_from_slice(&[0; 4]);
        self.file.push(self.segments.len() as u8);
        self.file.append(&mut self.segments);
        self.file.append(&mut self.body);
        let sum = crc(&self.file[start..]);
        self.file[start + 22..start + 26].copy_from_slice(&sum.to_le_bytes());
        self.sequence += 1;
        self.page_start = self.granule;
    }
}

/// Ogg's CRC-32: polynomial 0x04C11DB7, not reflected, starting at 0, nothing inverted.
fn crc(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0, |sum, &byte| {
        (0..8).fold(sum ^ u32::from(byte) << 24, |s, _| if s >> 31 == 1 { s << 1 ^ 0x04C1_1DB7 } else { s << 1 })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (flags, granule, sequence, segment table) of each page, its checksum checked.
    fn pages(file: &[u8]) -> Vec<(u8, u64, u32, Vec<u8>)> {
        let (mut pages, mut at) = (Vec::new(), 0);
        while at < file.len() {
            assert_eq!(&file[at..at + 5], b"OggS\0");
            let table = file[at + 27..at + 27 + file[at + 26] as usize].to_vec();
            let end = at + 27 + table.len() + table.iter().map(|&s| s as usize).sum::<usize>();
            let mut page = file[at..end].to_vec();
            let sum = u32::from_le_bytes(page[22..26].try_into().unwrap());
            page[22..26].fill(0);
            assert_eq!(crc(&page), sum);
            pages.push((page[5], u64::from_le_bytes(page[6..14].try_into().unwrap()), u32::from_le_bytes(page[18..22].try_into().unwrap()), table));
            at = end;
        }
        pages
    }

    #[test]
    fn checksum_matches_the_published_check_value() {
        // CRC-32/CKSUM's check value for "123456789" is 0x765E7680; it is the same sum
        // with the result inverted.
        assert_eq!(crc(b"123456789"), !0x765E_7680);
    }

    #[test]
    fn packets_fill_pages_of_a_second() {
        let mut w = OggWriter::new(7, 312);
        for i in 1..=120u64 {
            w.packet(&[0; 80], i * 960);
        }
        let pages = pages(&w.finish(120 * 960 - 600));
        let found: Vec<_> = pages.iter().map(|(flags, granule, seq, table)| (*flags, *granule, *seq, table.len())).collect();
        assert_eq!(found, [(2, 0, 0, 1), (0, 0, 1, 1), (0, 48_000, 2, 50), (0, 96_000, 3, 50), (4, 114_600, 4, 20)]);
    }

    #[test]
    fn long_packets_are_laced_and_never_overfill_a_page() {
        let mut w = OggWriter::new(7, 312);
        w.packet(&[1; 255], 960);
        w.packet(&[1; 600], 1_920);
        for i in 3..=52u64 {
            w.packet(&[1; 1_275], i * 960);
        }
        let pages = pages(&w.finish(52 * 960));
        assert_eq!(pages[2].3[..5], [255, 0, 255, 255, 90]);
        assert!(pages[2..].len() > 1 && pages.iter().all(|p| p.3.len() <= 255));
    }
}
