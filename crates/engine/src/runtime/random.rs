//! The engine's own random numbers: results must not change between versions
//! of Rust or of any library.
//!
//! Every visit to a node has its own stream, keyed by seed, run, node and how
//! often the run has visited that node. So a change to one part of a project
//! leaves the rolls elsewhere as they were.

/// The increment of SplitMix64.
const GAMMA: u64 = 0x9e37_79b9_7f4a_7c15;

/// The output function of SplitMix64.
fn mix(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// FNV-1a, 64 bits.
fn hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// What stands for a node in its stream's key. Names have no dots.
pub(super) fn identity(graph: &str, node: &str) -> u64 {
    hash(format!("{graph}.{node}").as_bytes())
}

/// What keys a stream of a node that is for something other than running it.
pub(super) fn keyed(identity: u64, purpose: &str) -> u64 {
    identity ^ hash(purpose.as_bytes())
}

/// Where a module's random numbers come from in one node visit.
pub(crate) enum Dice {
    /// Nothing has been rolled yet.
    Unused,
    /// The stream of the visit, which later rolls carry on from.
    Seeded(Stream),
    /// Every outcome is being followed, so there is nothing to roll.
    Exact,
    /// A number was asked for while following every outcome.
    Refused(Stream),
}

impl Dice {
    /// The next number of the visit with this seed, run, node and count.
    pub fn next(&mut self, (seed, run, node, visit): (u64, u64, u64, u32)) -> f64 {
        match self {
            Dice::Seeded(stream) | Dice::Refused(stream) => stream.next_f64(),
            Dice::Unused => {
                let mut stream = Stream::new(seed, run, node, visit);
                let number = stream.next_f64();
                *self = Dice::Seeded(stream);
                number
            }
            // Numbers still vary, so that a module waiting for one in some
            // range ends.
            Dice::Exact => {
                let mut stream = Stream(0);
                let number = stream.next_f64();
                *self = Dice::Refused(stream);
                number
            }
        }
    }
}

/// A SplitMix64 sequence.
pub(crate) struct Stream(u64);

impl Stream {
    /// The stream of one visit to a node; `visit` counts from 0.
    pub fn new(seed: u64, run: u64, node: u64, visit: u32) -> Self {
        let key = [seed, run, node, u64::from(visit)]
            .into_iter()
            .fold(0u64, |key, part| mix(key.wrapping_add(GAMMA) ^ part));
        Self(key)
    }

    pub(super) fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(GAMMA);
        mix(self.0)
    }

    /// A number from 0 up to, but not including, 1.
    pub fn next_f64(&mut self) -> f64 {
        const SCALE: f64 = 1.0 / (1u64 << 53) as f64;
        (self.next_u64() >> 11) as f64 * SCALE
    }
}

#[cfg(test)]
mod tests {
    use super::{Stream, hash, identity};

    #[test]
    fn is_splitmix64() {
        // Published outputs of the reference implementation.
        let mut zero = Stream(0);
        assert_eq!(zero.next_u64(), 0xe220_a839_7b1d_cdaf);
        assert_eq!(zero.next_u64(), 0x6e78_9e6a_a1b9_65f4);
        assert_eq!(zero.next_u64(), 0x06c4_5d18_8009_454f);
        let mut other = Stream(1_234_567);
        assert_eq!(other.next_u64(), 6_457_827_717_110_365_317);
        assert_eq!(other.next_u64(), 3_203_168_211_198_807_973);
        assert_eq!(other.next_u64(), 9_817_491_932_198_370_423);
    }

    #[test]
    fn hashes_with_fnv_1a() {
        // Published test values.
        assert_eq!(hash(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(hash(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(hash(b"foobar"), 0x8594_4171_f739_67e8);
    }

    // A change to these changes every result anyone has recorded. They were
    // computed separately, in Python.
    #[test]
    fn streams_stay_the_same() {
        let node = identity("flip", "coin");
        assert_eq!(node, NODE);
        for (seed, run, visit, expected) in STREAMS {
            let mut stream = Stream::new(seed, run, node, visit);
            assert_eq!([stream.next_u64(), stream.next_u64()], expected);
        }
        let mut stream = Stream::new(1, 2, node, 3);
        assert_eq!(stream.next_f64(), FLOAT);
    }

    const NODE: u64 = 0x9984_9c2a_8267_ea55;
    /// Seed, run, visit, and the first two numbers of the stream.
    const STREAMS: [(u64, u64, u32, [u64; 2]); 6] = [
        (0, 0, 0, [0x87d8_f5c1_da82_2a43, 0xe0ad_d854_89ba_327a]),
        (1, 2, 3, [0xf902_741a_5119_6b72, 0x5c32_390f_070f_171e]),
        (1, 3, 3, [0x7a60_e28b_6d19_68a2, 0xd30c_c8f5_5778_9c42]),
        (2, 2, 3, [0xf673_ed96_d14a_e781, 0xda53_470b_a5ea_683b]),
        (1, 2, 4, [0x043f_7f8c_e308_355a, 0x420a_4aef_e927_2ff3]),
        (
            u64::MAX,
            u64::MAX,
            1,
            [0xe42d_05b7_0a10_cf45, 0x4066_481e_fbb2_209f],
        ),
    ];
    const FLOAT: f64 = 0.972693687844275;
}
