//! Reads which libraries a finished executable loads at launch, and which only at first use.

/// The libraries that an executable names in its two import tables.
#[derive(Debug, PartialEq)]
pub struct Imports {
    /// The libraries that Windows loads before `main`.
    pub at_launch: Vec<String>,
    /// The libraries that load at the first call into them.
    pub delayed: Vec<String>,
}

/// The place of an entry in the data directory of the optional header, the size of one descriptor
/// in its table, and the offset of the library's name in that descriptor.
struct Table {
    directory: usize,
    descriptor: usize,
    name: usize,
}

const IMPORT: Table = Table {
    directory: 1,
    descriptor: 20,
    name: 12,
};

const DELAY_IMPORT: Table = Table {
    directory: 13,
    descriptor: 32,
    name: 4,
};

/// Reads the imports of the PE image in `bytes`. Returns `None` if it is not a whole image.
pub fn read(bytes: &[u8]) -> Option<Imports> {
    let image = Image::parse(bytes)?;
    Some(Imports {
        at_launch: image.libraries(&IMPORT)?,
        delayed: image.libraries(&DELAY_IMPORT)?,
    })
}

/// Checks that every library in `expected` loads late, and that none loads at launch.
pub fn check_delayed(imports: &Imports, expected: &[&str]) -> Result<(), String> {
    let has = |list: &[String], library: &str| {
        list.iter().any(|found| found.eq_ignore_ascii_case(library))
    };
    for library in expected {
        if has(&imports.at_launch, library) {
            return Err(format!("{library} loads at launch and not at first use"));
        }
        if !has(&imports.delayed, library) {
            return Err(format!(
                "nothing uses {library} any more: remove it from DELAYED_LIBRARIES"
            ));
        }
    }
    Ok(())
}

/// A PE image as it is in its file.
struct Image<'a> {
    bytes: &'a [u8],
    /// The offset of the data directory, and how many entries it has.
    directory: (usize, usize),
    /// The offset of the section table, and how many sections it has.
    sections: (usize, usize),
}

impl<'a> Image<'a> {
    fn parse(bytes: &'a [u8]) -> Option<Self> {
        let header = index(u32_at(bytes, 0x3C)?)?;
        if bytes.get(header..header.checked_add(4)?)? != b"PE\0\0" {
            return None;
        }
        let sections = usize::from(u16_at(bytes, header + 6)?);
        let optional = header + 24;
        let optional_size = usize::from(u16_at(bytes, header + 20)?);
        // The two formats differ in the size of the addresses before the data directory.
        let directory = match u16_at(bytes, optional)? {
            0x10B => optional + 96,
            0x20B => optional + 112,
            _ => return None,
        };
        Some(Self {
            bytes,
            directory: (directory, index(u32_at(bytes, directory - 4)?)?),
            sections: (optional + optional_size, sections),
        })
    }

    /// Gets the library names in one table, which a descriptor of zeros ends. An image without the
    /// table has none.
    fn libraries(&self, table: &Table) -> Option<Vec<String>> {
        let mut libraries = Vec::new();
        if table.directory >= self.directory.1 {
            return Some(libraries);
        }
        let start = u32_at(self.bytes, self.directory.0 + table.directory * 8)?;
        if start == 0 {
            return Some(libraries);
        }
        let mut descriptor = self.offset(start)?;
        loop {
            let name = u32_at(self.bytes, descriptor + table.name)?;
            if name == 0 {
                return Some(libraries);
            }
            let text = self.bytes.get(self.offset(name)?..)?;
            let end = text.iter().position(|&byte| byte == 0)?;
            libraries.push(String::from_utf8_lossy(&text[..end]).into_owned());
            descriptor += table.descriptor;
        }
    }

    /// Converts an address in the loaded image to an offset in the file.
    fn offset(&self, address: u32) -> Option<usize> {
        let (table, count) = self.sections;
        (0..count).find_map(|number| {
            let section = table + number * 40;
            let start = u32_at(self.bytes, section + 12)?;
            let size = u32_at(self.bytes, section + 16)?;
            let within = address.checked_sub(start).filter(|&within| within < size)?;
            index(u32_at(self.bytes, section + 20)?.checked_add(within)?)
        })
    }
}

fn index(value: u32) -> Option<usize> {
    usize::try_from(value).ok()
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    let field = bytes.get(at..at.checked_add(2)?)?;
    Some(u16::from_le_bytes(field.try_into().ok()?))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    let field = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes(field.try_into().ok()?))
}

#[cfg(test)]
mod tests {
    use super::{Imports, check_delayed, read};

    /// Makes an image with one section, which has `KERNEL32.dll` in the import table and
    /// `dwrite.dll` in the delay-load table.
    fn image(magic: u16, directory: usize) -> Vec<u8> {
        const HEADER: usize = 0x40;
        const OPTIONAL: usize = HEADER + 24;
        const OPTIONAL_SIZE: usize = 0xF0;
        const RAW: usize = 0x200;
        const ADDRESS: usize = 0x1000;
        let mut bytes = vec![0u8; 0x400];
        let mut put = |at: usize, value: usize, size: usize| {
            bytes[at..at + size].copy_from_slice(&value.to_le_bytes()[..size]);
        };
        put(0x3C, HEADER, 4);
        put(HEADER, 0x4550, 4);
        put(HEADER + 6, 1, 2);
        put(HEADER + 20, OPTIONAL_SIZE, 2);
        put(OPTIONAL, usize::from(magic), 2);
        put(OPTIONAL + directory - 4, 16, 4);
        put(OPTIONAL + directory + 8, ADDRESS, 4);
        put(OPTIONAL + directory + 13 * 8, ADDRESS + 0x40, 4);
        let section = OPTIONAL + OPTIONAL_SIZE;
        put(section + 12, ADDRESS, 4);
        put(section + 16, 0x200, 4);
        put(section + 20, RAW, 4);
        put(RAW + 12, ADDRESS + 0x100, 4);
        put(RAW + 0x40 + 4, ADDRESS + 0x120, 4);
        bytes[RAW + 0x100..][..12].copy_from_slice(b"KERNEL32.dll");
        bytes[RAW + 0x120..][..10].copy_from_slice(b"dwrite.dll");
        bytes
    }

    #[test]
    fn both_tables_are_read_from_both_formats() {
        for (magic, directory) in [(0x10B, 96), (0x20B, 112)] {
            assert_eq!(
                read(&image(magic, directory)),
                Some(Imports {
                    at_launch: vec!["KERNEL32.dll".into()],
                    delayed: vec!["dwrite.dll".into()],
                })
            );
        }
    }

    #[test]
    fn a_file_that_is_not_a_whole_image_has_no_imports() {
        assert_eq!(read(b"MZ"), None);
        assert_eq!(read(&image(0x20B, 112)[..0x240]), None);
    }

    /// The real linker wrote the program that runs this test.
    #[test]
    fn this_program_loads_kernel32_at_launch() {
        let program = std::env::current_exe().expect("the test has a path");
        let imports = read(&std::fs::read(program).expect("readable")).expect("an image");
        assert!(
            imports
                .at_launch
                .iter()
                .any(|library| library.eq_ignore_ascii_case("kernel32.dll")),
            "{imports:?}"
        );
    }

    #[test]
    fn a_library_must_be_delayed_and_not_imported() {
        let imports = Imports {
            at_launch: vec!["KERNEL32.dll".into()],
            delayed: vec!["DWrite.dll".into()],
        };
        assert_eq!(check_delayed(&imports, &["dwrite.dll"]), Ok(()));
        assert!(check_delayed(&imports, &["kernel32.dll"]).is_err());
        assert!(check_delayed(&imports, &["bcrypt.dll"]).is_err());
    }
}
