use super::{test_support::{batch, event}, *};

#[test]
fn codec_retains_negative_deltas_unknowns_and_boundary_integers() {
    let mut batch = batch();
    batch.events[0].hour = i32::MAX;
    batch.events[0].sequence = u32::MAX;
    batch.events[1].hour = i32::MIN;
    batch.events[1].sequence = 0;
    batch.events[1].command_country = Some(u32::MAX);
    batch.events[2].actor = 0;
    batch.events[2].player = -2;
    batch.events[2].origin = Origin::Unresolved;
    batch.events[2].command_country = None;
    let packet = Packet::pack(4, 1, 2, 0, 100, 220, 2, &batch).unwrap();
    assert_eq!(packet.unpack().unwrap(), batch);
    let mut bytes = Vec::new();
    packet.encode(&mut bytes).unwrap();
    assert_eq!(bytes.len(), packet.encoded_bytes().unwrap());
    let decoded = Packet::decode(&mut Decoder::new(&bytes), Layout::Clock).unwrap();
    assert_eq!(decoded, packet);
    for end in 0..bytes.len() {
        assert!(Packet::decode(&mut Decoder::new(&bytes[..end]), Layout::Clock).is_err());
    }
    let mut corrupt = packet;
    corrupt.raw_length += 1;
    assert!(corrupt.unpack().is_err());
}

#[test]
fn spans_keep_the_game_speed_and_clock_actions_their_player_and_control() {
    let mut batch = batch();
    batch.clock.push(ClockAction { qpc: 220, control: Control::Pause, actor: 0, player: -1, kind: u32::MAX });
    let packet = Packet::pack(4, 1, 2, 0, 100, 220, 0, &batch).unwrap();
    assert_eq!(packet.unpack().unwrap(), batch);
    for speed in [None, Some(-1), Some(5)] {
        let mut wrong = batch.clone();
        wrong.spans[0].speed = speed;
        assert!(Packet::pack(4, 1, 2, 0, 100, 220, 0, &wrong).is_err(), "speed {speed:?} is not a game speed");
    }
    let mut late = batch.clone();
    late.clock[0].qpc = 221;
    assert!(Packet::pack(4, 1, 2, 0, 100, 220, 0, &late).is_err());
    let control = crate::control::ControlRecord::PlayerCommands { session: 1, packet: Box::new(packet) };
    let mut bytes = Vec::new();
    control.encode(&mut bytes).unwrap();
    assert_eq!(bytes[0], crate::control::PLAYER_COMMANDS);
    assert_eq!(crate::control::ControlRecord::decode(&mut Decoder::new(&bytes)).unwrap(), control);
}

#[test]
fn compact_columns_keep_full_width_actor_residuals_and_backward_span_gaps() {
    let mut batch = batch();
    batch.events = (0..600)
        .map(|i| Event {
            actor: if i % 2 == 0 { u64::MAX } else { 0 },
            player: if i % 2 == 0 { i32::MIN } else { i32::MAX },
            command_country: if i % 2 == 0 { None } else { Some(u32::MAX) },
            qpc: i,
            hour: if i % 2 == 0 { i32::MAX } else { i32::MIN },
            sequence: if i % 2 == 0 { u32::MAX } else { 0 },
            kind: u32::MAX,
            origin: Origin::Unresolved,
            paused: i % 3 == 0,
        })
        .collect();
    batch.spans = vec![
        Span {
            from_qpc: 0,
            to_qpc: u64::MAX,
            hour: i32::MIN,
            complete: true,
            paused: false,
            speed: Some(0),
        },
        Span {
            from_qpc: 0,
            to_qpc: 0,
            hour: i32::MAX,
            complete: false,
            paused: true,
            speed: Some(4),
        },
    ];
    let packet = Packet::pack(
        u64::MAX,
        u64::MAX,
        u64::MAX,
        u64::MAX,
        0,
        u64::MAX,
        u64::MAX,
        &batch,
    )
    .unwrap();
    assert!(packet.compressed);
    assert_eq!(packet.unpack().unwrap(), batch);
    let mut bytes = Vec::new();
    packet.encode(&mut bytes).unwrap();
    assert_eq!(packet.encoded_bytes().unwrap(), bytes.len());
    assert_eq!(Packet::decode(&mut Decoder::new(&bytes), Layout::Clock).unwrap(), packet);
    for events in [Vec::new(), vec![event(1, 1, u64::MAX)]] {
        let batch = Batch {
            events,
            ..Default::default()
        };
        let packet = Packet::pack(1, 1, 1, 0, u64::MAX, u64::MAX, 0, &batch).unwrap();
        assert!(!packet.compressed);
        assert_eq!(packet.unpack().unwrap(), batch);
    }
}

#[test]
fn a_packet_written_before_spans_carried_speed_reads_as_written_and_keeps_its_bytes() {
    use super::test_support::{earlier_bytes, earlier_control};
    let control = earlier_control();
    let crate::control::ControlRecord::PlayerCommands { session, packet } = &control else {
        panic!("the earlier record is a player command packet");
    };
    assert_eq!((*session, packet.layout()), (7, Layout::Earlier));
    let batch = packet.unpack().unwrap();
    assert_eq!(batch.spans.iter().map(|span| (span.from_qpc, span.paused, span.speed)).collect::<Vec<_>>(), [(100, false, None), (150, true, None)]);
    assert!(batch.clock.is_empty());
    assert_eq!((batch.events.len(), batch.actors[0].name.as_slice()), (1, b"Vexil".as_slice()));
    let mut bytes = Vec::new();
    control.encode(&mut bytes).unwrap();
    assert_eq!(bytes, earlier_bytes(), "the raw fact is written back exactly as it was recorded");
    let records = crate::records::Records { controls: vec![control.clone()], ..Default::default() };
    let mut read = crate::records::Records::default();
    read.decode_into(&records.encode(replay_data::format::FormatVersion::CURRENT).unwrap()).unwrap();
    assert_eq!(read.controls, [control]);
}
