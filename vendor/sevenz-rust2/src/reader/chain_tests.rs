//! Not in the published 0.27.0: how many coders of a block read from one another.

use std::io::Cursor;
use std::ops::Range;

use super::*;

type Pairs = Vec<(u8, u8)>;

/// The coders of a block: for each how many streams it reads, and which stream each feeds.
#[derive(Debug)]
struct Shape {
    in_streams: Vec<u8>,
    bind_pairs: Pairs,
}

impl Shape {
    fn new(in_streams: impl Into<Vec<u8>>, bind_pairs: impl Into<Pairs>) -> Self {
        Self {
            in_streams: in_streams.into(),
            bind_pairs: bind_pairs.into(),
        }
    }

    /// Coders that each read what the one before puts out.
    fn row(coders: u8) -> Self {
        Self::new(
            vec![1; coders.into()],
            (1..coders).map(|n| (n - 1, n)).collect::<Pairs>(),
        )
    }

    /// The streams that no coder feeds.
    fn packed_streams(&self) -> Vec<u8> {
        let streams = 0..self.in_streams.iter().sum();
        streams
            .filter(|stream| self.bind_pairs.iter().all(|pair| pair.0 != *stream))
            .collect()
    }

    /// The block as a header states it. The coders are LZMA, which reads data as soon as it is
    /// built, and BCJ2 where one reads four streams.
    fn bytes(&self) -> Vec<u8> {
        let mut block = vec![self.in_streams.len() as u8];
        for &in_streams in &self.in_streams {
            if in_streams == 4 {
                block.extend([0x14, 3, 3, 1, 0x1B, 4, 1]);
            } else {
                block.extend([0x33, 3, 1, 1, in_streams, 1, 5, 0x5D, 0, 0x10, 0, 0]);
            }
        }
        block.extend(self.bind_pairs.iter().flat_map(|pair| [pair.0, pair.1]));
        let packed_streams = self.packed_streams();
        if packed_streams.len() > 1 {
            block.extend(packed_streams);
        }
        block
    }

    fn read(&self) -> Result<Block, Error> {
        let bytes = self.bytes();
        Archive::read_block(&mut bytes.as_slice(), bytes.len())
    }

    /// The description of a block that reads 64 bytes from each packed stream.
    fn streams_info(&self) -> Vec<u8> {
        let packed = self.packed_streams().len();
        let mut info = vec![K_PACK_INFO, 0, packed as u8, K_SIZE];
        info.extend(vec![64; packed]);
        info.extend([K_END, K_UNPACK_INFO, K_FOLDER, 1, 0]);
        info.extend(self.bytes());
        info.push(K_CODERS_UNPACK_SIZE);
        info.extend(vec![64; self.in_streams.len()]);
        info.extend([K_END, K_SUB_STREAMS_INFO, K_END, K_END]);
        info
    }

    /// An archive whose list of files is packed in this block.
    fn as_list(&self) -> Source {
        Source::new(
            self.packed_streams().len(),
            &[&[K_ENCODED_HEADER], &self.streams_info()[..]].concat(),
        )
    }

    /// An archive whose only file is packed in this block.
    fn as_file(&self) -> Source {
        let file = [K_FILES_INFO, 1, K_NAME, 5, 0, b'a', 0, 0, 0, K_END, K_END];
        let header = [
            &[K_HEADER, K_MAIN_STREAMS_INFO],
            &self.streams_info()[..],
            &file,
        ]
        .concat();
        Source::new(self.packed_streams().len(), &header)
    }
}

/// An archive that counts how often its packed data is read.
struct Source {
    archive: Cursor<Vec<u8>>,
    packed: Range<u64>,
    reads: usize,
}

impl Source {
    fn new(packed_streams: usize, header: &[u8]) -> Self {
        let packed = vec![0; packed_streams * 64];
        let mut start = (packed.len() as u64).to_le_bytes().to_vec();
        start.extend((header.len() as u64).to_le_bytes());
        start.extend(crc32fast::hash(header).to_le_bytes());
        let crc = crc32fast::hash(&start).to_le_bytes();
        let archive = [SEVEN_Z_SIGNATURE, &[0, 4], &crc, &start, &packed, header].concat();
        let packed = SIGNATURE_HEADER_SIZE..SIGNATURE_HEADER_SIZE + packed.len() as u64;
        Self {
            archive: Cursor::new(archive),
            packed,
            reads: 0,
        }
    }

    /// Unpacks the archive: how that ends, and how often packed data was read.
    fn unpack(mut self) -> (Result<(), Error>, usize) {
        let password = Password::empty();
        let result =
            Archive::read_with_memory_limit(&mut self, &password, 1024).and_then(|archive| {
                BlockDecoder::new(1, 0, &archive, &password, &mut self).for_each_entries(
                    &mut |_entry, reader| Ok(reader.read_to_end(&mut Vec::new()).is_ok()),
                )
            });
        (result.map(drop), self.reads)
    }
}

impl Read for Source {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.reads += usize::from(self.packed.contains(&self.archive.position()));
        self.archive.read(buf)
    }
}

impl Seek for Source {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.archive.seek(pos)
    }
}

/// A first coder of many inputs, `row` coders that read one stream each, and as many that read
/// none. Counted by its streams the block is short; its coders stand in a row.
fn beside_coders_without_input(row: u8) -> Shape {
    let in_streams = [vec![row + 1], vec![1; row.into()], vec![0; row.into()]].concat();
    let mut bind_pairs: Pairs = (1..row).map(|n| (n + 1, n)).collect();
    bind_pairs.push((0, row));
    bind_pairs.extend((0..row).map(|n| (row + 1 + n, row + 1 + n)));
    Shape::new(in_streams, bind_pairs)
}

const LONG: &str = "Block has too many coders in a row";
const NO_INPUT: &str = "Coder must have at least one input stream";
const MANY_INPUTS: &str = "Multi input/output stream coders are not supported";

/// Unpacks an archive that must be refused for `reason` before its packed data is read.
#[track_caller]
fn refused(archive: Source, reason: &str) {
    match archive.unpack() {
        (Err(Error::Other(said) | Error::Unsupported(said)), 0) => assert_eq!(said, reason),
        other => panic!("not refused before reading: {other:?}"),
    }
}

#[test]
fn a_row_of_coders_is_read_up_to_the_bound() {
    let most = MAX_CODERS_IN_A_ROW as u8;
    for coders in 1..=most {
        let row = Shape::row(coders);
        assert!(
            row.as_list().unpack().1 > 0 && row.as_file().unpack().1 > 0,
            "{coders}"
        );
    }
    for coders in [most + 1, 64] {
        refused(Shape::row(coders).as_list(), LONG);
        refused(Shape::row(coders).as_file(), LONG);
    }
}

#[test]
fn coders_without_input_do_not_hide_a_row() {
    let seven = Shape::new(
        [2, 1, 1, 1, 1, 1, 0],
        [(0, 1), (1, 2), (5, 3), (3, 4), (2, 5), (6, 6)],
    );
    for shape in [
        seven,
        beside_coders_without_input(5),
        beside_coders_without_input(31),
    ] {
        refused(shape.as_list(), NO_INPUT);
        refused(shape.as_file(), NO_INPUT);
    }
}

#[test]
fn a_packed_list_of_files_has_no_coder_of_many_inputs() {
    // The streams' numbers are not the coders': the walk would go through all but the first.
    for (inputs, coders) in [(2, 6), (16, 49)] {
        let in_streams = [vec![inputs], vec![1; coders as usize - 1]].concat();
        let shape = Shape::new(in_streams, Shape::row(coders).bind_pairs);
        assert!(shape.read().is_ok());
        refused(shape.as_list(), MANY_INPUTS);
    }
}

#[test]
fn a_coder_of_four_inputs_has_the_same_bound() {
    let split = Shape::new([4, 1, 1, 1, 1], Shape::row(5).bind_pairs);
    assert!(split.as_file().unpack().1 > 0);
    refused(split.as_list(), MANY_INPUTS);
    // Its first stream passes through four coders, with it five.
    let deep = Shape::new([4, 1, 1, 1, 1], [(0, 1), (4, 2), (5, 3), (6, 4)]);
    refused(deep.as_list(), LONG);
    refused(deep.as_file(), LONG);
}

#[test]
fn coders_that_read_from_each_other_are_refused() {
    // A pair beside the coder that reads the packed stream, and one that has a coder of four.
    let plain = Shape::new([1; 3], [(0, 1), (1, 0)]);
    let split = Shape::new([4, 1, 1], [(0, 1), (4, 0)]);
    for shape in [plain, split] {
        refused(shape.as_list(), LONG);
        refused(shape.as_file(), LONG);
    }
}

/// Reads a block of COPY coders with every way to bind them. The inputs of one coder are alike:
/// which of them a coder feeds changes no depth, so they are taken in order.
fn read_each_binding(in_streams: &[u8], each: &mut dyn FnMut(Block, &[(u8, u8)])) {
    struct Walk<'a> {
        in_streams: &'a [u8],
        coders: Vec<u8>,
        taken: Vec<u8>,
        bind_pairs: Pairs,
        each: &'a mut dyn FnMut(Block, &[(u8, u8)]),
    }
    impl Walk<'_> {
        /// Binds the coders from `coder` on; `main` feeds none.
        fn bind(&mut self, coder: usize, main: usize) {
            if coder == self.in_streams.len() {
                return self.read();
            }
            if coder == main {
                return self.bind(coder + 1, main);
            }
            let mut first = 0;
            for reader in 0..self.in_streams.len() {
                if self.taken[reader] < self.in_streams[reader] {
                    self.bind_pairs
                        .push((first + self.taken[reader], coder as u8));
                    self.taken[reader] += 1;
                    self.bind(coder + 1, main);
                    self.taken[reader] -= 1;
                    self.bind_pairs.pop();
                }
                first += self.in_streams[reader];
            }
        }

        fn read(&mut self) {
            let coders = self.coders.len();
            self.coders
                .extend(self.bind_pairs.iter().flat_map(|pair| [pair.0, pair.1]));
            let streams = self.in_streams.iter().sum::<u8>();
            if usize::from(streams) > self.in_streams.len() {
                let mut first = 0;
                for (&taken, &inputs) in self.taken.iter().zip(self.in_streams) {
                    self.coders.extend(first + taken..first + inputs);
                    first += inputs;
                }
            }
            if let Ok(block) = Archive::read_block(&mut self.coders.as_slice(), self.coders.len()) {
                (self.each)(block, &self.bind_pairs);
            }
            self.coders.truncate(coders);
        }
    }
    let coders = in_streams
        .iter()
        .flat_map(|&in_streams| [0x11, 0, in_streams, 1]);
    let mut walk = Walk {
        in_streams,
        coders: [in_streams.len() as u8].into_iter().chain(coders).collect(),
        taken: vec![0; in_streams.len()],
        bind_pairs: Vec::new(),
        each,
    };
    for main in 0..in_streams.len() {
        walk.bind(0, main);
    }
}

/// How many coders `get_in_stream2` nests for the output of `coder`.
fn nest(block: &Block, coder: usize) -> usize {
    let first: u64 = block.coders[..coder]
        .iter()
        .map(|coder| coder.num_in_streams)
        .sum();
    let streams = first..first + block.coders[coder].num_in_streams;
    let feeding = streams.filter_map(|stream| block.find_bind_pair_for_in_stream(stream));
    1 + feeding
        .map(|pair| nest(block, pair.out_index as usize))
        .max()
        .unwrap_or(0)
}

/// Every way to give so many coders zero to three inputs each.
fn shapes(coders: u32) -> impl Iterator<Item = Vec<u8>> {
    (0..4u32.pow(coders))
        .map(move |number| (0..coders).map(|n| (number >> (2 * n) & 3) as u8).collect())
}

/// Whether a block of these coders goes to the plain walk, not to `build_decode_stack2`.
fn is_plain(in_streams: &[u8]) -> bool {
    in_streams
        .iter()
        .map(|&streams| usize::from(streams))
        .sum::<usize>()
        <= in_streams.len()
}

/// Checks every block of these coders that is read; says how many there are and the deepest nest.
fn check_depths(in_streams: &[u8]) -> (usize, usize) {
    // A coder may be refused by itself, whatever the binding.
    let unbound = Shape::new(in_streams, []).read();
    if matches!(&unbound, Err(Error::Other(said)) if said == NO_INPUT) {
        return (0, 0);
    }
    let (mut blocks, mut deepest) = (0, 0);
    read_each_binding(in_streams, &mut |block, bind_pairs| {
        let depth = if is_plain(in_streams) {
            block
                .ordered_coder_iter()
                .take_while(|(_, coder)| coder.num_in_streams == 1)
                .count()
        } else {
            // The list of files is refused by the numbers alone: once for all bindings.
            if blocks == 0 {
                refused(Shape::new(in_streams, bind_pairs).as_list(), MANY_INPUTS);
            }
            let is_main =
                |coder: &usize| block.find_bind_pair_for_out_stream(*coder as u64).is_none();
            nest(&block, (0..block.coders.len()).find(is_main).unwrap())
        };
        assert!(
            depth <= MAX_CODERS_IN_A_ROW,
            "{depth}: {in_streams:?} {bind_pairs:?}"
        );
        (blocks, deepest) = (blocks + 1, depth.max(deepest));
    });
    (blocks, deepest)
}

#[test]
fn no_block_that_is_read_nests_more_coders_than_the_bound() {
    // Seven coders are the fewest that hid a row from the bound, and only in the plain walk.
    let shapes = (1..=5)
        .flat_map(shapes)
        .chain(shapes(7).filter(|in_streams| is_plain(in_streams)));
    let deepest = shapes.map(|in_streams| check_depths(&in_streams).1).max();
    assert_eq!(deepest, Some(MAX_CODERS_IN_A_ROW));
}

#[test]
#[ignore = "19 million blocks: minutes without optimisation"]
fn no_block_of_six_coders_nests_more_than_the_bound() {
    let checked = shapes(6).map(|in_streams| check_depths(&in_streams));
    let (blocks, deepest) = checked.fold((0, 0), |sum, each| (sum.0 + each.0, each.1.max(sum.1)));
    assert_eq!(deepest, MAX_CODERS_IN_A_ROW, "{blocks}");
    println!("{blocks} blocks read");
}
