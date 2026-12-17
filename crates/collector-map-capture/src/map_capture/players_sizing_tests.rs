use super::{MapCapacities, MapCaptured, PlayersCopyContext, PlayersJob, copy_players_refresh};
use engine_native_memory::{Memory, memory::SliceMemory, walk::Outcome};
use engine_native::{ccountry, cgame_state};
use engine_native_politics::chuman;

const GS: usize = 0x10000;
const ROSTER: usize = 0x20000;

struct World {
    bytes: Vec<u8>,
    countries: usize,
    counts: usize,
}

impl World {
    fn new(country_count: u32, player_count: u32, platform_len: usize) -> Self {
        let slots = country_count as usize + 1;
        let countries = ROSTER + player_count as usize * engine_native_parts::chuman_layout::STRIDE;
        let links = countries + slots * 8;
        let counts = links + slots * 4;
        let objects = (counts + slots + 7) & !7;
        let heap = objects + slots * 16;
        let mut world = Self {
            bytes: vec![0; heap - GS + player_count as usize * (platform_len + 20)],
            countries,
            counts,
        };
        world.array(GS + cgame_state::PLAYER_RECORDS, ROSTER, player_count);
        world.array(GS + cgame_state::COUNTRIES, countries, country_count + 1);
        world.array(GS + cgame_state::COUNTRY_LINKS, links, country_count + 1);
        world.array(GS + cgame_state::HUMAN_STATUS, counts, country_count + 1);
        for slot in 1..=country_count {
            let pointer = objects + slot as usize * 16;
            world.put(
                countries + slot as usize * 8,
                &(pointer as u64).to_le_bytes(),
            );
            world.put(links + slot as usize * 4, &slot.to_le_bytes());
            world.put(pointer, &(ccountry::VTABLE_RVA.0 as u64).to_le_bytes());
            world.put(pointer + ccountry::ID, &slot.to_le_bytes());
            world.put(counts + slot as usize, &[slot as u8]);
        }
        for index in 0..player_count {
            let address = ROSTER + index as usize * engine_native_parts::chuman_layout::STRIDE;
            let text = heap + index as usize * (platform_len + 20);
            world.put(address, &(engine_native_parts::chuman_layout::VTABLE_RVA.0 as u64).to_le_bytes());
            world.put(address + chuman::PLAYER_KEY, &(index as i32).to_le_bytes());
            world.put(
                address + engine_native_parts::chuman_layout::COUNTRY_TAG,
                &(index % country_count + 1).to_le_bytes(),
            );
            world.put(address + chuman::FLAGS, &[index as u8]);
            world.string(address + chuman::PLATFORM_USER, text, platform_len, index as u8);
            world.string(
                address + chuman::NAME,
                text + platform_len + 1,
                18,
                (index + 1) as u8,
            );
        }
        world
    }

    fn memory(&self) -> SliceMemory<'_> {
        SliceMemory {
            base: GS,
            bytes: &self.bytes,
        }
    }

    fn put(&mut self, address: usize, value: &[u8]) {
        self.bytes[address - GS..address - GS + value.len()].copy_from_slice(value);
    }

    fn array(&mut self, address: usize, data: usize, count: u32) {
        self.put(address, &(data as u64).to_le_bytes());
        self.put(address + 8, &count.to_le_bytes());
        self.put(address + 12, &count.to_le_bytes());
    }

    fn string(&mut self, address: usize, source: usize, len: usize, value: u8) {
        assert!(len > 15);
        self.put(address, &(source as u64).to_le_bytes());
        self.put(address + 16, &(len as u64).to_le_bytes());
        self.put(address + 24, &(len as u64).to_le_bytes());
        self.bytes[source - GS..source - GS + len].fill(value);
    }
}



fn capture(memory: &impl Memory, job: &mut PlayersJob, captured: &mut MapCaptured) {
    let report =
    // SAFETY: This is the admitted hour's roster request and its authenticated image.
    unsafe { copy_players_refresh(
        memory,
        PlayersCopyContext {
            base: 0,
            game_state: GS,
        },
        job,
    ) };
    assert!(report.raw_ok);
    // SAFETY: Decode is settling the matching job into its originating frame.
    unsafe { captured.decode_players_payload(0, job, &mut [0; 2]) };
}

#[test]
fn raw_controllers_preserve_reserved_physical_aliases() {
    let mut world = World::new(3, 1, 29);
    let first_pointer = world.counts + 4;
    let reserved = (first_pointer + 7) & !7;
    world.put(world.countries, &(reserved as u64).to_le_bytes());
    world.put(world.countries + 8, &(reserved as u64).to_le_bytes());
    world.put(reserved, &(ccountry::VTABLE_RVA.0 as u64).to_le_bytes());
    world.put(reserved + ccountry::ID, &0_u32.to_le_bytes());
    let mut job = PlayersJob::new();
    let mut captured =
    // SAFETY: These are session-measured map capacities or capacities owned by an isolated
    // fixture.
    unsafe { MapCaptured::with_capacities(&MapCapacities::default()) };
    capture(&world.memory(), &mut job, &mut captured);
    assert_eq!(captured.human_controllers.outcome, Outcome::Rows { len: 2 });
    assert_eq!(captured.human_controllers.rows[0].country, 2);
    assert_eq!(captured.human_controllers.rows[1].country, 3);
}
