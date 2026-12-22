//! A whole ACD made by hand, small enough to read in a test, covering what
//! the public sample files do not have: a protected rung, a protected
//! routine, a rung that will not parse, a rung with no text, a routine of
//! unknown type, an unknown software version.

use crate::build::{self, RoutineListing};
use crate::comments::testing::{description, routine_text};
use crate::comps::testing::{fafa, payload};
use crate::comps::RECORD_OBJECT;
use crate::container::testing::container;
use crate::dat::testing::dat;
use crate::dat::MAGIC_FAFA;
use crate::nameless::testing::{index, line, object};
use crate::regions::testing::{region, regnlink, utf16};
use crate::AcdReader;
use rung_model::reader::{ReadError, ReadOptions, Reader, Source};
use rung_model::{
    OpaqueReason, Project, RoutineBody, RungContent, Severity, TagKind, TagUsage, TaskKind,
};

pub(crate) const END: u32 = 0xFFFF_FFFF;
pub(crate) const PROGRAM_COMMENT_ID: u16 = 7;
pub(crate) const CLASS_PROGRAM: u16 = 0x68;

pub(crate) fn collection(id: u32, parent: u32, name: &str) -> (u16, Vec<u8>) {
    (MAGIC_FAFA, fafa(id, parent, name, 0, &[]))
}

pub(crate) fn object_record(id: u32, parent: u32, name: &str, payload: &[u8]) -> (u16, Vec<u8>) {
    (MAGIC_FAFA, fafa(id, parent, name, RECORD_OBJECT, payload))
}

pub(crate) fn routine(id: u32, name: &str, sub_id: u16, language: u16) -> (u16, Vec<u8>) {
    let mut main = vec![0u8; 60];
    main[0..2].copy_from_slice(&0x6Du16.to_le_bytes());
    main[2..4].copy_from_slice(&sub_id.to_le_bytes());
    main[0x30..0x32].copy_from_slice(&language.to_le_bytes());
    object_record(id, 11, name, &payload(0x6D, 0, &main, &[]))
}

pub(crate) fn tag(
    id: u32,
    name: &str,
    data_type: u32,
    usage: u8,
    access: u8,
    constant: bool,
    alias: bool,
) -> (u16, Vec<u8>) {
    let mut main = vec![0u8; 60];
    main[12..16].copy_from_slice(&4u32.to_le_bytes());
    main[28..32].copy_from_slice(&data_type.to_le_bytes());
    let mut settings = vec![0u8; 590];
    settings[0x20E] = usage;
    settings[0x21E] = access;
    settings[0x21F] = u8::from(constant);
    let mut attrs = vec![(0x01u32, settings)];
    if alias {
        attrs.push((0x66, vec![1, 0, 0, 0]));
    }
    object_record(id, 3, name, &payload(0x6B, 0, &main, &attrs))
}

pub(crate) fn xml(text: &str) -> Vec<u8> {
    let mut out = vec![0xFF, 0xFE];
    out.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
    out
}

pub(crate) fn quick_info(version: &str) -> Vec<u8> {
    xml(&format!(
        "<LogixQuickInfo Name=\"Line1\"><Description>Filler line</Description><SWVersion String=\"RSLogix 5000 v{version}\"/><DeviceIdentity MajorRevision=\"34\" MinorRevision=\"11\"/></LogixQuickInfo>"
    ))
}

fn comps() -> Vec<u8> {
    let mut task_settings = 1u16.to_le_bytes().to_vec();
    task_settings.extend_from_slice(&u32::from(PROGRAM_COMMENT_ID).to_le_bytes());
    dat(&[
        object_record(
            1,
            0,
            "Line1",
            &payload(
                0x8E,
                0,
                &[],
                &[(0x6A, utf16("AB_ETHIP-1\\10.0.0.5\\Backplane\\0\0"))],
            ),
        ),
        collection(2, 1, "RxProgramCollection"),
        collection(3, 1, "RxTagCollection"),
        collection(4, 1, "RxTaskCollection"),
        collection(5, 1, "RxDataTypeCollection"),
        collection(6, 1, "RxMapDeviceCollection"),
        object_record(
            10,
            2,
            "Filler",
            &payload(
                CLASS_PROGRAM,
                PROGRAM_COMMENT_ID,
                &[],
                &[(0x12D, 20u32.to_le_bytes().to_vec())],
            ),
        ),
        collection(11, 10, "RxRoutineCollection"),
        routine(20, "Main", 1, 1),
        routine(21, "Recipe", 2, 4),
        routine(22, "Locked", 3, 6),
        routine(23, "Odd", 4, 9),
        routine(24, "Loop", 5, 2),
        routine(25, "Crc", 6, 5),
        tag(30, "Start", 40, 0x01, 0, false, false),
        tag(31, "Motor", 40, 0x01, 2, true, true),
        tag(32, "$hidden", 40, 0x01, 0, false, false),
        object_record(
            40,
            5,
            "BOOL",
            &payload(0x6C, 0, &[], &[(0x67, vec![1, 0, 0, 0])]),
        ),
        object_record(
            41,
            5,
            "Recipe_T",
            &payload(0x6C, 0, &[], &[(0x67, vec![0; 4]), (0x69, vec![0; 4])]),
        ),
        object_record(
            50,
            4,
            "Fast",
            &payload(0x70, 0, &[], &[(0x01, task_settings)]),
        ),
        object_record(60, 6, "Local", &payload(0x69, 0, &[], &[])),
    ])
}

fn regions() -> Vec<u8> {
    dat(&[
        (
            MAGIC_FAFA,
            region(100, "Rung NT", &utf16("XIC(@0000001e@)OTE(@1f@);")),
        ),
        (
            MAGIC_FAFA,
            region(101, "Rung NT", &[0x00, 0xAA, 0x96, 0xAA, 0x10, 0x20]),
        ),
        (MAGIC_FAFA, region(102, "Rung NT", &utf16("XIC(@1e@"))),
        (
            MAGIC_FAFA,
            region(104, "Rung NT", &utf16("OTE(@deadbeef@);")),
        ),
        (
            MAGIC_FAFA,
            region(
                105,
                "Rung NT",
                &utf16("Lib.dll/crc/<RA_ExternalRoutines_XML/>"),
            ),
        ),
    ])
}

fn links() -> Vec<u8> {
    regnlink(&[
        (0, 0, 20, 20, 100),
        (0, 0xA1, 20, 100, 101),
        (0xFFFF, 0xA1, 20, 555, 556),
        (0, 0xA2, 20, 101, 102),
        (0, 0xA3, 20, 102, 103),
        (0, 0xA4, 20, 103, 104),
        (0, 0xA5, 20, 104, END),
        (0, 0, 25, 25, 105),
        (0, 0, 25, 105, END),
    ])
}

fn nameless() -> Vec<u8> {
    let bodies = vec![
        object(70, 21, &[]),
        object(71, 70, &[]),
        index(72, 71, &[80, 81]),
        line(80, 72, "@1f@ := @1e@;  "),
        line(81, 72, "// done"),
    ];
    dat(&bodies
        .into_iter()
        .map(|body| (MAGIC_FAFA, body))
        .collect::<Vec<_>>())
}

fn comments() -> Vec<u8> {
    let key = (u32::from(PROGRAM_COMMENT_ID) << 16) | u32::from(CLASS_PROGRAM);
    dat(&[
        (MAGIC_FAFA, routine_text(key, 1, None, "Main logic")),
        (
            MAGIC_FAFA,
            routine_text(key, 1, Some(0xA1), "Start the motor\r\nwhen asked"),
        ),
        (
            MAGIC_FAFA,
            routine_text(key, 1, Some(0xBEEF), "A comment with no rung"),
        ),
        (
            MAGIC_FAFA,
            routine_text(key, 9, Some(0xA1), "Another routine's comment"),
        ),
    ])
}

fn file(version: &str) -> Vec<u8> {
    container(&[
        ("Version.Log", b"V34.01.00/3843.001: Saved 1/1/2025 by someone\r\n"),
        ("QuickInfo.XML", &quick_info(version)),
        ("Comps.Dat", &comps()),
        ("SbRegion.Dat", &regions()),
        ("RegnLink.Dat", &links()),
        ("Nameless.Dat", &nameless()),
        ("Comments.Dat", &comments()),
        (
            "TagInfo.XML",
            &xml("<LogixTagInfo><DataTypes><DataType Name=\"Recipe_T\"><Description>A recipe</Description><Members><Member Name=\"Speed\" DataType=\"DINT\"/></Members></DataType></DataTypes><Tags><Tag Name=\"Start\"><Description>Start button</Description></Tag></Tags></LogixTagInfo>"),
        ),
    ])
}

fn read(bytes: &[u8]) -> Result<Project, ReadError> {
    AcdReader.read(
        &Source::File {
            name: "Line1.ACD",
            bytes,
        },
        &ReadOptions::default(),
    )
}

fn codes(project: &Project) -> Vec<&str> {
    project
        .diagnostics
        .iter()
        .map(|d| d.code.as_str())
        .collect()
}

#[test]
fn the_whole_file_is_read() {
    let project = read(&file("34.01")).unwrap();
    let controller = &project.controller;
    assert_eq!(controller.name, "Line1");
    assert_eq!(
        project
            .source
            .properties
            .get("CommPath")
            .map(String::as_str),
        Some("AB_ETHIP-1\\10.0.0.5\\Backplane\\0")
    );
    assert_eq!(controller.description.as_deref(), Some("Filler line"));
    assert_eq!(controller.revision.as_deref(), Some("34.11"));
    assert_eq!(project.source.software.as_deref(), Some("RSLogix 5000"));
    assert_eq!(project.source.software_version.as_deref(), Some("34.01"));
    assert_eq!(project.source.omitted.tag_values, 2);
    assert_eq!(project.source.omitted.timestamps, 1);

    let program = &controller.programs[0];
    assert_eq!(program.name, "Filler");
    assert_eq!(program.main_routine.as_deref(), Some("Main"));
    let names: Vec<&str> = program.routines.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["Crc", "Locked", "Loop", "Main", "Odd", "Recipe"]);

    assert_eq!(controller.tasks[0].name, "Fast");
    assert_eq!(controller.tasks[0].programs, ["Filler"]);
    assert_eq!(controller.modules[0].name, "Local");

    let types: Vec<&str> = controller
        .data_types
        .iter()
        .map(|t| t.name.as_str())
        .collect();
    assert_eq!(types, ["Recipe_T"], "built-in types are not listed");
    assert_eq!(
        controller.data_types[0].description.as_deref(),
        Some("A recipe")
    );
    assert_eq!(controller.data_types[0].members[0].data_type, "DINT");
    assert!(!codes(&project).contains(&"untested-version"));
}

#[test]
fn tags_carry_type_size_access_and_marks() {
    let project = read(&file("34.01")).unwrap();
    let tags = &project.controller.tags;
    let names: Vec<&str> = tags.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(
        names,
        ["Motor", "Start"],
        "names Logix makes up for itself are left out"
    );
    let motor = &tags[0];
    assert_eq!(motor.data_type, "BOOL");
    assert_eq!(motor.dimensions.as_deref(), Some("4"));
    assert_eq!(motor.external_access.as_deref(), Some("Read Only"));
    assert!(motor.constant);
    assert_eq!(
        motor.kind,
        TagKind::Base,
        "alias, produced and consumed cannot be told apart, so none is claimed"
    );
    assert_eq!(motor.alias_for, None);
    let start = &tags[1];
    assert_eq!(start.external_access.as_deref(), Some("Read/Write"));
    assert_eq!(start.usage, TagUsage::Unspecified);
    assert_eq!(start.description.as_deref(), Some("Start button"));
    assert!(codes(&project).contains(&"tag-kind-not-read"));
}

#[test]
fn ladder_rungs_come_out_in_link_order_with_what_went_wrong() {
    let project = read(&file("34.01")).unwrap();
    let main = project.controller.programs[0]
        .routines
        .iter()
        .find(|r| r.name == "Main")
        .unwrap();
    assert_eq!(main.description.as_deref(), Some("Main logic"));
    let RoutineBody::Rungs(rungs) = &main.body else {
        panic!("{:?}", main.body)
    };
    assert_eq!(rungs.len(), 5);

    assert!(matches!(rungs[0].content, RungContent::Ladder(_)));
    assert_eq!(
        rungs[0].comment.as_deref(),
        Some("Start the motor\nwhen asked")
    );
    assert_eq!(rungs[0].number, 0);

    let RungContent::Opaque(closed) = &rungs[1].content else {
        panic!()
    };
    assert_eq!(closed.reason, OpaqueReason::Protected);
    assert!(closed.text.is_empty(), "protected content stays closed");

    let RungContent::Opaque(broken) = &rungs[2].content else {
        panic!()
    };
    assert_eq!(broken.reason, OpaqueReason::Unrecognised);
    assert_eq!(broken.text, "XIC(Start");

    let RungContent::Opaque(missing) = &rungs[3].content else {
        panic!()
    };
    assert!(missing.text.is_empty());

    assert!(matches!(rungs[4].content, RungContent::Ladder(_)));
    assert!(rungs.iter().skip(1).all(|rung| rung.comment.is_none()));

    let codes = codes(&project);
    for code in [
        "protected-routine",
        "rung-not-parsed",
        "rung-missing",
        "unresolved-reference",
        "rung-comment-unplaced",
        "rung-comments-best-effort",
        "acd-best-effort",
    ] {
        assert!(codes.contains(&code), "{code} missing from {codes:?}");
    }
}

#[test]
fn listings_give_the_text_an_export_would() {
    let listing = build::read(&file("34.01"), &ReadOptions::default())
        .unwrap()
        .listing;
    let main: &RoutineListing = listing.iter().find(|l| l.routine == "Main").unwrap();
    assert_eq!(main.kind, "RLL");
    assert_eq!(
        main.rungs,
        [
            "XIC(Start)OTE(Motor);",
            "",
            "XIC(Start",
            "",
            "OTE(@deadbeef@);"
        ]
    );
    let recipe = listing.iter().find(|l| l.routine == "Recipe").unwrap();
    assert_eq!(
        (recipe.kind.as_str(), &recipe.lines),
        (
            "ST",
            &vec!["Motor := Start;".to_string(), "// done".to_string()]
        )
    );
}

#[test]
fn other_languages_are_text_or_closed_boxes() {
    let project = read(&file("34.01")).unwrap();
    let routines = &project.controller.programs[0].routines;
    let find = |name: &str| routines.iter().find(|r| r.name == name).unwrap();

    assert_eq!(
        find("Recipe").body,
        RoutineBody::Text(vec!["Motor := Start;".into(), "// done".into()])
    );
    assert!(find("Locked").is_protected());
    let RoutineBody::Opaque(locked) = &find("Locked").body else {
        panic!()
    };
    assert!(locked.text.is_empty());
    let RoutineBody::Opaque(odd) = &find("Odd").body else {
        panic!()
    };
    assert_eq!(odd.reason, OpaqueReason::Unrecognised);
    let RoutineBody::Opaque(chart) = &find("Loop").body else {
        panic!()
    };
    assert_eq!(chart.reason, OpaqueReason::Unsupported);

    // An external routine keeps its declaration as stored; it is not a rung.
    let RoutineBody::Opaque(external) = &find("Crc").body else {
        panic!()
    };
    assert_eq!(external.text, "Lib.dll/crc/<RA_ExternalRoutines_XML/>");

    let codes = codes(&project);
    for code in [
        "protected-routine",
        "routine-type-unknown",
        "opaque-fbd",
        "external-routine",
    ] {
        assert!(codes.contains(&code), "{code} missing from {codes:?}");
    }
}

#[test]
fn an_unknown_version_is_said_not_fatal() {
    for version in ["29.00", "99.01"] {
        let project = read(&file(version)).unwrap();
        let note = project
            .diagnostics
            .iter()
            .find(|d| d.code == "untested-version")
            .unwrap();
        assert_eq!(note.severity, Severity::Warning);
        assert!(note.message.contains(version));
        assert_eq!(project.controller.programs.len(), 1);
    }
    // No QuickInfo at all: still read, still said.
    let bare = container(&[("Comps.Dat", &comps())]);
    let project = read(&bare).unwrap();
    let codes = codes(&project);
    assert!(
        codes.contains(&"untested-version") && codes.contains(&"member-missing"),
        "{codes:?}"
    );
    assert_eq!(project.controller.name, "Line1");
}

#[test]
fn reading_twice_gives_the_same_fingerprint() {
    let bytes = file("34.01");
    let (a, b) = (read(&bytes).unwrap(), read(&bytes).unwrap());
    assert_eq!(a.fingerprint(), b.fingerprint());
    assert_eq!(a, b);
}

#[test]
fn a_file_with_no_project_in_it_is_an_error() {
    let no_comps = container(&[("QuickInfo.XML", &quick_info("34.01"))]);
    assert!(matches!(read(&no_comps), Err(ReadError::Malformed { .. })));

    let empty = container(&[("Comps.Dat", &dat(&[]))]);
    assert!(matches!(read(&empty), Err(ReadError::Malformed { .. })));

    let no_controller = container(&[("Comps.Dat", &dat(&[collection(2, 0, "Stray")]))]);
    assert!(matches!(
        read(&no_controller),
        Err(ReadError::Malformed { .. })
    ));
}

#[test]
fn a_record_that_fits_neither_layout_is_an_error_not_a_guess() {
    // A modern record with a stray word where the old layout keeps the object
    // id: read in the old layout it has no class, so there is no controller.
    let mut old = fafa(1, 0, "Line1", RECORD_OBJECT, &payload(0x8E, 0, &[], &[]));
    old[12..16].copy_from_slice(&77u32.to_le_bytes());
    let bytes = container(&[("Comps.Dat", &dat(&[(MAGIC_FAFA, old)]))]);
    let error = read(&bytes).unwrap_err();
    assert!(matches!(error, ReadError::Malformed { .. }), "{error:?}");
}

#[test]
fn limits_are_kept() {
    let bytes = file("34.01");
    let source = Source::File {
        name: "Line1.ACD",
        bytes: &bytes,
    };
    let small_file = ReadOptions {
        max_file_bytes: 100,
        ..ReadOptions::default()
    };
    assert!(matches!(
        AcdReader.read(&source, &small_file),
        Err(ReadError::Refused { .. })
    ));
    let small_budget = ReadOptions {
        max_expanded_bytes: 64,
        ..ReadOptions::default()
    };
    assert!(matches!(
        AcdReader.read(&source, &small_budget),
        Err(ReadError::Refused { .. })
    ));
}

#[test]
fn every_cut_and_every_flipped_byte_is_answered() {
    let bytes = file("34.01");
    for cut in (0..bytes.len()).step_by(7) {
        let _ = read(&bytes[..cut]);
    }
    let mut copy = bytes.clone();
    for at in (0..bytes.len()).step_by(3) {
        for flip in [0xFFu8, 0x80, 0x01] {
            copy[at] ^= flip;
            let _ = read(&copy);
            copy[at] = bytes[at];
        }
    }
}

/// A real project with its members unpacked, so that damage reaches the
/// record decoders instead of stopping at the gzip checksum.
fn unpacked_real_file() -> Vec<u8> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/third_party/acd/logixdb/Test.ACD");
    let packed = std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let opened = crate::container::Container::open(&packed).unwrap();
    let mut budget = rung_safe::inflate::Budget::new(crate::container::MAX_MEMBERS, 1 << 30);
    let names: Vec<String> = opened.names().map(str::to_string).collect();
    let members: Vec<(String, Vec<u8>)> = names
        .into_iter()
        .filter_map(|name| {
            let data = opened.member(&name, &mut budget).ok()??.into_owned();
            Some((name, data))
        })
        .collect();
    let borrowed: Vec<(&str, &[u8])> = members
        .iter()
        .map(|(n, d)| (n.as_str(), d.as_slice()))
        .collect();
    container(&borrowed)
}

#[test]
fn a_real_file_damaged_inside_its_databases_is_answered() {
    let bytes = unpacked_real_file();
    let whole = read(&bytes).unwrap();
    assert_eq!(
        whole.controller.programs.len(),
        5,
        "the unpacked copy reads like the original"
    );

    // A fixed sequence of positions and values, the same on every run.
    let mut state = 0x2545_F491_4F6C_DD1Du64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let mut copy = bytes.clone();
    for _ in 0..120 {
        let mut touched = Vec::new();
        for _ in 0..8 {
            let at = (next() % bytes.len() as u64) as usize;
            touched.push(at);
            copy[at] = next() as u8;
        }
        let _ = read(&copy);
        for at in touched {
            copy[at] = bytes[at];
        }
    }
    for step in 1..24 {
        let _ = read(&bytes[..bytes.len() * step / 24]);
    }
}

/// A second small project for what the first does not hold: descriptions
/// kept in `Comments.Dat`, a program in the version 37 shape, and an Add-On
/// Instruction whose tags are not stored in interface order.
mod described {
    use super::*;

    const CLASS_TAG: u16 = 0x6B;
    const CLASS_ADD_ON: u16 = 0x338;

    fn tag_in(
        id: u32,
        parent: u32,
        name: &str,
        own_id: u16,
        comment_id: u16,
        usage: u8,
    ) -> (u16, Vec<u8>) {
        let mut main = vec![0u8; 60];
        main[2..4].copy_from_slice(&own_id.to_le_bytes());
        let mut settings = vec![0u8; 590];
        settings[0x20E] = usage;
        object_record(
            id,
            parent,
            name,
            &payload(CLASS_TAG, comment_id, &main, &[(0x01, settings)]),
        )
    }

    /// Program settings as version 37 writes them: no main routine
    /// attribute, two words at the end instead.
    fn settings_v37(main_own_id: u32, second: u32) -> Vec<u8> {
        let mut settings = vec![0u8; 4194];
        settings.extend_from_slice(&main_own_id.to_le_bytes());
        settings.extend_from_slice(&second.to_le_bytes());
        settings
    }

    /// Task settings in the long shape: type byte, period and watchdog in
    /// microseconds.
    fn timed(mut settings: Vec<u8>, kind: u8, rate_us: u32, watchdog_us: u32) -> Vec<u8> {
        settings.resize(4372, 0);
        settings[4252] = kind;
        settings[4114..4118].copy_from_slice(&rate_us.to_le_bytes());
        settings[4272..4276].copy_from_slice(&watchdog_us.to_le_bytes());
        settings
    }

    fn comps(second_routine: u32) -> Vec<u8> {
        let mut task_settings = 1u16.to_le_bytes().to_vec();
        task_settings.extend_from_slice(&u32::from(PROGRAM_COMMENT_ID).to_le_bytes());
        dat(&[
            object_record(1, 0, "Line1", &payload(0x8E, 0, &[], &[])),
            collection(2, 1, "RxProgramCollection"),
            collection(3, 1, "RxTagCollection"),
            collection(4, 1, "RxTaskCollection"),
            collection(6, 1, "RxMapDeviceCollection"),
            collection(7, 1, "RxUDIDefinitionCollection"),
            object_record(
                10,
                2,
                "Filler",
                &payload(
                    CLASS_PROGRAM,
                    PROGRAM_COMMENT_ID,
                    &[],
                    &[(0x01, settings_v37(2, second_routine))],
                ),
            ),
            collection(11, 10, "RxRoutineCollection"),
            routine(20, "Other", 1, 1),
            routine(21, "Main", 2, 1),
            collection(12, 10, "RxTagCollection"),
            tag_in(30, 3, "Start", 0, 0x89, 0),
            tag_in(31, 3, "Stop", 0, 0x8A, 0),
            tag_in(32, 12, "Count", 5, 0, 0),
            object_record(
                50,
                4,
                "Fast",
                &payload(0x70, 1, &[], &[(0x01, task_settings.clone())]),
            ),
            object_record(
                51,
                4,
                "Slow",
                &payload(
                    0x70,
                    2,
                    &[],
                    &[(0x01, timed(task_settings.clone(), 2, 2_500, 500_000))],
                ),
            ),
            object_record(
                52,
                4,
                "Always",
                &payload(
                    0x70,
                    3,
                    &[],
                    &[(0x01, timed(task_settings.clone(), 4, 10_000, 500_000))],
                ),
            ),
            object_record(
                53,
                4,
                "Odd",
                &payload(
                    0x70,
                    4,
                    &[],
                    &[(0x01, timed(task_settings, 9, 10_000, 500_000))],
                ),
            ),
            object_record(60, 6, "Local", &payload(0x69, 0x24, &[], &[])),
            object_record(70, 7, "Scale", &payload(CLASS_ADD_ON, 9, &[], &[])),
            collection(71, 70, "RxTagCollection"),
            tag_in(72, 71, "Result", 3, 0, 0x08),
            tag_in(73, 71, "EnableIn", 1, 0, 0x04),
            tag_in(74, 71, "Raw", 2, 0, 0x04),
        ])
    }

    fn comments() -> Vec<u8> {
        let program = (u32::from(PROGRAM_COMMENT_ID) << 16) | u32::from(CLASS_PROGRAM);
        dat(&[
            (MAGIC_FAFA, description(0x0089_006B, 0, 0, "Start button")),
            (MAGIC_FAFA, description(program, CLASS_TAG, 5, "Parts made")),
            (MAGIC_FAFA, description(program, 0, 0, "Fills the line")),
            (MAGIC_FAFA, description(0x0001_0070, 0, 0, "Every 10 ms")),
            (MAGIC_FAFA, description(0x0024_0069, 0, 0, "The rack")),
            (
                MAGIC_FAFA,
                description(0x0009_0338, CLASS_TAG, 2, "Raw counts"),
            ),
        ])
    }

    fn file(second_routine: u32) -> Vec<u8> {
        container(&[
            ("Version.Log", b"V37.00.00: Saved 1/1/2026 by someone\r\n"),
            ("QuickInfo.XML", &quick_info("37.00")),
            ("Comps.Dat", &comps(second_routine)),
            ("SbRegion.Dat", &dat(&[])),
            ("RegnLink.Dat", &links()),
            ("Comments.Dat", &comments()),
            (
                "TagInfo.XML",
                &xml("<LogixTagInfo><Tags><Tag Name=\"Start\"><Description>An older text</Description></Tag><Tag Name=\"Stop\"><Description>Stop button</Description></Tag></Tags></LogixTagInfo>"),
            ),
        ])
    }

    #[test]
    fn descriptions_come_from_the_comment_records() {
        let project = read(&file(0)).unwrap();
        let controller = &project.controller;
        let described = |name: &str| {
            controller
                .tags
                .iter()
                .find(|tag| tag.name == name)
                .and_then(|tag| tag.description.clone())
        };
        assert_eq!(described("Start").as_deref(), Some("Start button"));
        // No record of its own: TagInfo.XML is asked.
        assert_eq!(described("Stop").as_deref(), Some("Stop button"));
        let program = &controller.programs[0];
        assert_eq!(program.description.as_deref(), Some("Fills the line"));
        assert_eq!(program.tags[0].description.as_deref(), Some("Parts made"));
        let fast = controller
            .tasks
            .iter()
            .find(|task| task.name == "Fast")
            .unwrap();
        assert_eq!(fast.description.as_deref(), Some("Every 10 ms"));
        assert_eq!(
            controller.modules[0].description.as_deref(),
            Some("The rack")
        );
        let raw = &controller.add_ons[0].parameters[1];
        assert_eq!(
            (raw.name.as_str(), raw.description.as_deref()),
            ("Raw", Some("Raw counts"))
        );
    }

    #[test]
    fn a_version_37_program_names_its_main_routine_by_own_id() {
        let project = read(&file(0)).unwrap();
        assert_eq!(
            project.controller.programs[0].main_routine.as_deref(),
            Some("Main")
        );
        assert_eq!(project.controller.programs[0].fault_routine, None);
        assert!(!codes(&project).contains(&"fault-routine-not-read"));
        // A second word is reported, not taken for a fault routine.
        let project = read(&file(1)).unwrap();
        assert_eq!(project.controller.programs[0].fault_routine, None);
        assert!(codes(&project).contains(&"fault-routine-not-read"));
    }

    #[test]
    fn task_type_period_and_watchdog_are_read_from_the_long_settings_only() {
        let project = read(&file(0)).unwrap();
        let task = |name: &str| {
            project
                .controller
                .tasks
                .iter()
                .find(|task| task.name == name)
                .unwrap()
        };
        // Short settings: the programs are read, the rest is left unsaid.
        assert_eq!(task("Fast").kind, TaskKind::Other("unknown".to_string()));
        assert_eq!(
            (task("Fast").rate.clone(), task("Fast").watchdog.clone()),
            (None, None)
        );
        assert_eq!(task("Fast").programs, ["Filler"]);
        assert_eq!(task("Slow").kind, TaskKind::Periodic);
        assert_eq!(task("Slow").rate.as_deref(), Some("2.5"));
        assert_eq!(task("Slow").watchdog.as_deref(), Some("500"));
        assert_eq!(task("Always").kind, TaskKind::Continuous);
        assert_eq!(task("Always").rate, None);
        // A type byte this reader has not seen.
        assert_eq!(task("Odd").kind, TaskKind::Other("unknown".to_string()));
        assert_eq!(task("Odd").watchdog, None);
        assert_eq!(task("Slow").priority, None);
    }

    #[test]
    fn add_on_parameters_come_in_the_order_of_their_own_ids() {
        let project = read(&file(0)).unwrap();
        let names: Vec<&str> = project.controller.add_ons[0]
            .parameters
            .iter()
            .map(|tag| tag.name.as_str())
            .collect();
        assert_eq!(names, ["EnableIn", "Raw", "Result"]);
    }

    #[test]
    fn every_cut_and_every_flipped_byte_is_answered() {
        let bytes = file(1);
        for cut in (0..bytes.len()).step_by(7) {
            let _ = read(&bytes[..cut]);
        }
        let mut copy = bytes.clone();
        for at in (0..bytes.len()).step_by(3) {
            for flip in [0xFFu8, 0x80, 0x01] {
                copy[at] ^= flip;
                let _ = read(&copy);
                copy[at] = bytes[at];
            }
        }
    }
}
