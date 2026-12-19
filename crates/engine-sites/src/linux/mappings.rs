use std::{fs, io, ops::Range, path::Path};

pub struct ExecutableMappings {
    pub base: usize,
    pub text: Vec<(Range<usize>, usize)>,
}

impl ExecutableMappings {
    pub fn read(process: &Path, inode: u64) -> io::Result<Self> {
        let auxv = fs::read(process.join("auxv"))?;
        let word = size_of::<usize>();
        let headers = auxv
            .chunks_exact(2 * word)
            .find_map(|entry| {
                let (tag, value) = entry.split_at(word);
                (usize::from_ne_bytes(tag.try_into().unwrap()) == libc::AT_PHDR as usize)
                    .then(|| usize::from_ne_bytes(value.try_into().unwrap()))
            })
            .ok_or_else(|| io::Error::other("Missing native game program headers"))?;
        let maps = fs::read(process.join("maps"))?;
        Self::parse(&String::from_utf8_lossy(&maps), inode, headers)
    }

    fn parse(maps: &str, inode: u64, headers: usize) -> io::Result<Self> {
        let mut base = None;
        let mut text = Vec::new();
        for line in maps.lines() {
            let mut fields = line.split_ascii_whitespace();
            let (Some(range), Some(mode), Some(offset)) =
                (fields.next(), fields.next(), fields.next())
            else {
                continue;
            };
            // A subvolume's stat device can differ from the device in maps.
            // AT_PHDR identifies the main image even if another mount reuses its inode.
            if fields.nth(1).and_then(|value| value.parse().ok()) != Some(inode) {
                continue;
            }
            let Some((start, end)) = range.split_once('-') else {
                continue;
            };
            let address = |s| usize::from_str_radix(s, 16).map_err(io::Error::other);
            let range = address(start)?..address(end)?;
            let offset = address(offset)?;
            if offset == 0 && range.contains(&headers) {
                base = Some(range.start);
            }
            if mode == "r-xp" {
                text.push((range, offset));
            }
        }
        let base = base.ok_or_else(|| io::Error::other("Missing native game image"))?;
        Ok(Self { base, text })
    }
}

#[cfg(test)]
mod tests {
    use super::ExecutableMappings;

    #[test]
    fn subvolume_device_numbers_do_not_hide_the_main_game_image() {
        let maps = "1000-2000 r--p 00000000 08:01 17 /lib/other
3000-4000 r--p 00000000 00:2a 17 /games/hoi4
4000-6000 r-xp 00001000 00:2a 17 /games/hoi4
7000-8000 r--p 00000000 00:2a 17 /games/hoi4";
        let image = ExecutableMappings::parse(maps, 17, 0x3040).unwrap();
        assert_eq!(image.base, 0x3000);
        assert_eq!(image.text, [(0x4000..0x6000, 0x1000)]);
        assert!(ExecutableMappings::parse(maps, 17, 0x6040).is_err());
        assert!(ExecutableMappings::parse(maps, 42, 0x3040).is_err());
    }
}
