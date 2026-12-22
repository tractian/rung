//! The public projects that come with an L5X of themselves: what the ACD
//! reader recovers is held against the L5X, text for text. The LogixDb L5X
//! is a Logix Designer export. The two Studio5000Emulator L5X files are not
//! laid out as Logix Designer writes an export; they read as the files the
//! projects were made from.

mod common;

use common::{codes, counts, export_listings, fixture, listings, read_acd, read_l5x, Counts};
use rung_model::{DateKind, Program, Project, RoutineBody, Tag, TagKind};

const AOILAB_ACD: &str = "third_party/acd/studio5000emulator/AOILab.ACD";
const AOILAB_L5X: &str = "third_party/acd/studio5000emulator/AOILab.L5X";
const CONVEYOR_ACD: &str = "third_party/acd/studio5000emulator/ConveyorDemo.ACD";
const CONVEYOR_L5X: &str = "third_party/acd/studio5000emulator/ConveyorDemo.L5X";
const CICD_ACD: &str = "third_party/acd/ra-logix-cicd/ExampleForCICD_L85E.ACD";
const CICD_L5X: &str = "third_party/acd/ra-logix-cicd/ExampleForCICD_L85E.L5X";
const LOGIXDB_ACD: &str = "third_party/acd/logixdb/Test.ACD";
const LOGIXDB_L5X: &str = "third_party/acd/logixdb/Test.L5X";

fn names<T>(items: &[T], name: impl Fn(&T) -> &str) -> Vec<String> {
    items.iter().map(|item| name(item).to_string()).collect()
}

type TagFacts = (String, String, Option<String>, Option<String>, bool);

/// Name, type, size, access and constant mark of the tags of one scope. An
/// export gives an alias no type of its own, and the project file does not
/// say which tags are aliases, so the names in `untyped` are compared
/// without their type.
fn tag_facts(tags: &[Tag], untyped: &[String]) -> Vec<TagFacts> {
    let mut facts: Vec<_> = tags
        .iter()
        .map(|tag| {
            let data_type = if untyped.contains(&tag.name) {
                String::new()
            } else {
                tag.data_type.clone()
            };
            (
                tag.name.clone(),
                data_type,
                tag.dimensions.clone(),
                tag.external_access.clone(),
                tag.constant,
            )
        })
        .collect();
    facts.sort();
    facts
}

fn aliases(tags: &[Tag]) -> Vec<String> {
    tags.iter()
        .filter(|tag| tag.kind == TagKind::Alias)
        .map(|tag| tag.name.clone())
        .collect()
}

/// The tags of the project file that the (older) export also has.
fn also_in(tags: &[Tag], other: &[Tag]) -> Vec<Tag> {
    tags.iter()
        .filter(|tag| other.iter().any(|o| o.name == tag.name))
        .cloned()
        .collect()
}

fn program<'a>(project: &'a Project, name: &str) -> &'a Program {
    project
        .controller
        .programs
        .iter()
        .find(|p| p.name == name)
        .expect("the program is there")
}

/// Routine by routine: same canonical logic for every ladder and structured
/// text routine the two readers both hold as logic.
fn assert_same_logic(acd: &Project, l5x: &Project, skip: &[(&str, &str)]) -> usize {
    let mut compared = 0;
    let pairs = acd
        .controller
        .programs
        .iter()
        .map(|p| (&p.name, &p.routines))
        .chain(
            acd.controller
                .add_ons
                .iter()
                .map(|a| (&a.name, &a.routines)),
        );
    for (owner, routines) in pairs {
        let theirs = l5x
            .controller
            .programs
            .iter()
            .map(|p| (&p.name, &p.routines))
            .chain(
                l5x.controller
                    .add_ons
                    .iter()
                    .map(|a| (&a.name, &a.routines)),
            )
            .find(|(name, _)| *name == owner)
            .map(|(_, routines)| routines)
            .expect("the export has the same owner");
        for routine in routines {
            if skip.contains(&(owner.as_str(), routine.name.as_str())) {
                continue;
            }
            let other = theirs
                .iter()
                .find(|r| r.name == routine.name)
                .expect("the export has the routine");
            if matches!(routine.body, RoutineBody::Rungs(_) | RoutineBody::Text(_)) {
                assert_eq!(
                    routine.canonical_text(),
                    other.canonical_text(),
                    "{owner}/{}",
                    routine.name
                );
                compared += 1;
            }
        }
    }
    compared
}

/// Every routine of the project file against the same routine of the L5X,
/// rung text for rung text after `tidy`. Returns how many rungs were compared.
fn assert_same_rung_text(
    acd: &str,
    l5x: &str,
    routines: usize,
    tidy: impl Fn(&str) -> String,
) -> usize {
    let ours = listings(&fixture(acd));
    let theirs = export_listings(&fixture(l5x));
    assert_eq!(ours.len(), routines);
    assert_eq!(ours.len(), theirs.len());
    let mut rungs = 0;
    for (a, b) in ours.iter().zip(&theirs) {
        assert_eq!(
            (&a.owner, &a.routine, &a.kind, a.in_add_on),
            (&b.owner, &b.routine, &b.kind, b.in_add_on)
        );
        assert_eq!(a.kind, "RLL", "{}/{}", a.owner, a.routine);
        assert_eq!(a.rungs.len(), b.rungs.len(), "{}/{}", a.owner, a.routine);
        for (x, y) in a.rungs.iter().zip(&b.rungs) {
            assert_eq!(tidy(x), tidy(y), "{}/{}", a.owner, a.routine);
            rungs += 1;
        }
    }
    rungs
}

#[test]
fn aoilab_v35_logic_text_equals_the_l5x() {
    let as_written = |text: &str| text.to_string();
    assert_eq!(
        assert_same_rung_text(AOILAB_ACD, AOILAB_L5X, 7, as_written),
        11
    );
}

/// Logix Designer stores a branch as `[XIC(a) ,XIC(b) ]`. This L5X was not
/// written by Logix Designer and has `[XIC(a),XIC(b)]`, so the two rungs
/// with branches are equal only once spaces are taken out. The other eight
/// are equal as written.
#[test]
fn conveyor_v35_logic_text_equals_the_l5x_but_for_branch_spacing() {
    let without_spaces = |text: &str| text.replace(' ', "");
    assert_eq!(
        assert_same_rung_text(CONVEYOR_ACD, CONVEYOR_L5X, 2, without_spaces),
        10
    );
    let ours = listings(&fixture(CONVEYOR_ACD));
    let theirs = export_listings(&fixture(CONVEYOR_L5X));
    let differing = ours
        .iter()
        .zip(&theirs)
        .flat_map(|(a, b)| a.rungs.iter().zip(&b.rungs))
        .filter(|(x, y)| x != y)
        .count();
    assert_eq!(differing, 2);
    assert!(theirs
        .iter()
        .flat_map(|l| &l.rungs)
        .all(|r| !r.contains(' ')));
}

#[test]
fn aoilab_v35_model_matches_the_l5x() {
    let acd = read_acd(&fixture(AOILAB_ACD));
    let l5x = read_l5x(&fixture(AOILAB_L5X));
    let expected = Counts {
        programs: 1,
        add_ons: 3,
        routines: 7,
        rungs: 11,
        rungs_as_ladder: 11,
        controller_tags: 16,
        tasks: 1,
        modules: 1,
        ..Counts::default()
    };
    assert_eq!(counts(&acd), expected);
    // The L5X lists no modules; the project file has the controller itself.
    assert_eq!(
        counts(&l5x),
        Counts {
            modules: 0,
            ..expected
        }
    );
    assert_eq!(names(&acd.controller.modules, |m| &m.name), ["Local"]);
    assert_eq!(acd.controller.name, l5x.controller.name);
    assert_eq!(acd.source.software_version.as_deref(), Some("35.03"));
    assert_eq!(assert_same_logic(&acd, &l5x, &[]), 7);

    assert_eq!(aliases(&l5x.controller.tags), Vec::<String>::new());
    assert_eq!(
        tag_facts(&acd.controller.tags, &[]),
        tag_facts(&l5x.controller.tags, &[])
    );
    let (ours, theirs) = (program(&acd, "MainProgram"), program(&l5x, "MainProgram"));
    assert_eq!(tag_facts(&ours.tags, &[]), tag_facts(&theirs.tags, &[]));
    assert_eq!(ours.main_routine.as_deref(), Some("MainRoutine"));
    assert_eq!(ours.main_routine, theirs.main_routine);
    assert_eq!(ours.fault_routine, theirs.fault_routine);

    assert_eq!(
        names(&acd.controller.data_types, |t| &t.name),
        names(&l5x.controller.data_types, |t| &t.name)
    );
    assert_eq!(acd.controller.tasks[0].programs, ["MainProgram"]);
    assert_eq!(
        acd.controller.tasks[0].programs,
        l5x.controller.tasks[0].programs
    );

    assert_eq!(
        names(&acd.controller.add_ons, |a| &a.name),
        ["LabAccumulator", "LabScale", "LabWrapper"]
    );
    let mut parameters = 0;
    for (ours, theirs) in acd.controller.add_ons.iter().zip(&l5x.controller.add_ons) {
        assert_eq!(ours.name, theirs.name);
        assert_eq!(
            names(&ours.parameters, |t| &t.name),
            names(&theirs.parameters, |t| &t.name),
            "{}",
            ours.name
        );
        let locals = |tags: &[Tag]| -> Vec<(String, String)> {
            tags.iter()
                .map(|t| (t.name.clone(), t.data_type.clone()))
                .collect()
        };
        assert_eq!(
            locals(&ours.local_tags),
            locals(&theirs.local_tags),
            "{}",
            ours.name
        );
        for (a, b) in ours.parameters.iter().zip(&theirs.parameters) {
            assert_eq!(
                (&a.usage, &a.data_type),
                (&b.usage, &b.data_type),
                "{}/{}",
                ours.name,
                a.name
            );
            parameters += 1;
        }
    }
    assert_eq!(parameters, 15);
}

#[test]
fn conveyor_v35_model_matches_the_l5x() {
    let acd = read_acd(&fixture(CONVEYOR_ACD));
    let l5x = read_l5x(&fixture(CONVEYOR_L5X));
    let expected = Counts {
        programs: 1,
        routines: 2,
        rungs: 10,
        rungs_as_ladder: 10,
        rung_comments: 10,
        controller_tags: 14,
        tasks: 1,
        modules: 1,
        ..Counts::default()
    };
    assert_eq!(counts(&acd), expected);
    assert_eq!(
        counts(&l5x),
        Counts {
            modules: 0,
            ..expected
        }
    );
    assert_eq!(acd.source.software_version.as_deref(), Some("35.03"));
    assert_eq!(assert_same_logic(&acd, &l5x, &[]), 2);
    let (ours, theirs) = (program(&acd, "MainProgram"), program(&l5x, "MainProgram"));
    assert_eq!(ours.main_routine.as_deref(), Some("MainRoutine"));
    assert_eq!(ours.main_routine, theirs.main_routine);
    assert_eq!(ours.fault_routine, theirs.fault_routine);
    assert_eq!(names(&acd.controller.modules, |m| &m.name), ["Local"]);
    assert_eq!(
        tag_facts(&acd.controller.tags, &[]),
        tag_facts(&l5x.controller.tags, &[])
    );
    assert_eq!(
        acd.controller.tasks[0].programs,
        l5x.controller.tasks[0].programs
    );
}

#[test]
fn conveyor_v35_rung_comments_sit_on_the_same_rungs() {
    let acd = read_acd(&fixture(CONVEYOR_ACD));
    let l5x = read_l5x(&fixture(CONVEYOR_L5X));
    let comments = |project: &Project| -> Vec<(String, u32, String)> {
        let mut found = Vec::new();
        for routine in &program(project, "MainProgram").routines {
            let RoutineBody::Rungs(rungs) = &routine.body else {
                panic!("{} is ladder", routine.name)
            };
            for rung in rungs {
                if let Some(comment) = &rung.comment {
                    found.push((
                        routine.name.clone(),
                        rung.number,
                        comment.trim().to_string(),
                    ));
                }
            }
        }
        found
    };
    assert_eq!(comments(&acd), comments(&l5x));
    // Every rung of both routines carries one.
    assert_eq!(comments(&acd).len(), 10);
    assert!(codes(&acd).contains(&"rung-comments-best-effort"));
}

/// The path to the controller, under the name the L5X gives it. Only the
/// CICD project has one; the others hold none in either form.
#[test]
fn the_comm_path_is_the_one_in_the_l5x() {
    let pairs = [
        (AOILAB_ACD, AOILAB_L5X),
        (CONVEYOR_ACD, CONVEYOR_L5X),
        (LOGIXDB_ACD, LOGIXDB_L5X),
        (CICD_ACD, CICD_L5X),
    ];
    let path = |project: &Project| project.source.properties.get("CommPath").cloned();
    for (acd, l5x) in pairs {
        assert_eq!(
            path(&read_acd(&fixture(acd))),
            path(&read_l5x(&fixture(l5x))),
            "{acd}"
        );
    }
    assert_eq!(
        path(&read_acd(&fixture(CICD_ACD))).as_deref(),
        Some("EmulateEthernet\\127.0.0.1")
    );
}

#[test]
fn v35_files_are_read_without_errors_or_a_version_warning() {
    for path in [AOILAB_ACD, CONVEYOR_ACD] {
        let acd = read_acd(&fixture(path));
        let codes = codes(&acd);
        assert!(
            codes.contains(&"acd-best-effort") && !codes.contains(&"untested-version"),
            "{path}: {codes:?}"
        );
        assert!(
            acd.diagnostics
                .iter()
                .all(|d| d.severity != rung_model::Severity::Error),
            "{path}: {:?}",
            acd.diagnostics
        );
    }
}

#[test]
fn logixdb_v32_other_languages_are_said_to_be_closed() {
    let acd = read_acd(&fixture(LOGIXDB_ACD));
    let codes = codes(&acd);
    assert!(
        codes.contains(&"opaque-fbd") && codes.contains(&"opaque-sfc"),
        "{codes:?}"
    );
    assert!(
        codes.contains(&"acd-best-effort") && !codes.contains(&"untested-version"),
        "{codes:?}"
    );
    assert!(
        acd.diagnostics
            .iter()
            .all(|d| d.severity != rung_model::Severity::Error),
        "{:?}",
        acd.diagnostics
    );
}

#[test]
fn logixdb_v32_logic_text_equals_the_export() {
    let ours = listings(&fixture(LOGIXDB_ACD));
    let theirs = export_listings(&fixture(LOGIXDB_L5X));
    assert_eq!(ours.len(), 8);
    assert_eq!(ours.len(), theirs.len());
    let mut same = 0;
    for (a, b) in ours.iter().zip(&theirs) {
        assert_eq!(
            (&a.owner, &a.routine, &a.kind, a.in_add_on),
            (&b.owner, &b.routine, &b.kind, b.in_add_on)
        );
        if (a.owner.as_str(), a.routine.as_str()) == ("MainProgram", "Main") {
            // The project file was saved after the export was made and has
            // one rung the export does not.
            assert_eq!(a.rungs.len(), b.rungs.len() + 1);
            assert_eq!(
                a.rungs.last().map(String::as_str),
                Some("OTE(SimpleDint.[TestSimpleTag.IntMember]);")
            );
        } else {
            assert_eq!(a.rungs.len(), b.rungs.len(), "{}/{}", a.owner, a.routine);
        }
        for (x, y) in a.rungs.iter().zip(&b.rungs) {
            assert_eq!(x, y, "{}/{}", a.owner, a.routine);
            same += 1;
        }
        if a.kind == "ST" {
            assert_eq!(a.lines, b.lines, "{}/{}", a.owner, a.routine);
        }
    }
    assert_eq!(same, 16);
}

#[test]
fn logixdb_v32_model_matches_the_export() {
    let acd = read_acd(&fixture(LOGIXDB_ACD));
    let l5x = read_l5x(&fixture(LOGIXDB_L5X));
    assert_eq!(
        counts(&acd),
        Counts {
            programs: 5,
            add_ons: 1,
            routines: 8,
            rungs: 17,
            rungs_as_ladder: 17,
            rung_comments: 0,
            st_lines: 3,
            opaque_routines: 2,
            controller_tags: 42,
            program_tags: 25,
            data_types: 11,
            tasks: 3,
            modules: 37,
        }
    );
    assert_eq!(acd.source.software_version.as_deref(), Some("32.02"));
    assert_eq!(assert_same_logic(&acd, &l5x, &[("MainProgram", "Main")]), 5);

    assert_eq!(
        names(&acd.controller.programs, |p| &p.name),
        names(&l5x.controller.programs, |p| &p.name)
    );
    // The project file was saved after the export and has four more
    // controller tags; the 38 they share agree in every fact compared.
    assert_eq!(l5x.controller.tags.len(), 38);
    let shared = also_in(&acd.controller.tags, &l5x.controller.tags);
    assert_eq!(
        tag_facts(&shared, &[]),
        tag_facts(&l5x.controller.tags, &[])
    );
    for ours in &acd.controller.programs {
        let theirs = program(&l5x, &ours.name);
        let shared = also_in(&ours.tags, &theirs.tags);
        assert_eq!(
            tag_facts(&shared, &[]),
            tag_facts(&theirs.tags, &[]),
            "{}",
            ours.name
        );
        for (a, b) in shared.iter().zip(&theirs.tags) {
            assert_eq!((&a.name, &a.usage), (&b.name, &b.usage), "{}", ours.name);
        }
        assert_eq!(ours.main_routine, theirs.main_routine, "{}", ours.name);
        assert_eq!(ours.fault_routine, theirs.fault_routine, "{}", ours.name);
        assert_eq!(
            names(&ours.routines, |r| &r.name),
            names(&theirs.routines, |r| &r.name)
        );
    }
    assert_eq!(
        names(&acd.controller.data_types, |t| &t.name),
        names(&l5x.controller.data_types, |t| &t.name)
    );
    for (ours, theirs) in acd
        .controller
        .data_types
        .iter()
        .zip(&l5x.controller.data_types)
    {
        // An export writes a BOOL member as `BIT` with the hidden byte that
        // holds it; the project file's own summary says `BOOL`.
        let members = |tags: &[Tag]| -> Vec<(String, String)> {
            tags.iter()
                .map(|m| (m.name.clone(), m.data_type.replace("BIT", "BOOL")))
                .collect()
        };
        assert_eq!(
            members(&ours.members),
            members(&theirs.members),
            "{}",
            ours.name
        );
    }
    for ours in &acd.controller.tasks {
        let theirs = l5x
            .controller
            .tasks
            .iter()
            .find(|t| t.name == ours.name)
            .expect("the task is there");
        assert_eq!(ours.programs, theirs.programs, "{}", ours.name);
    }
    let (ours, theirs) = (&acd.controller.add_ons[0], &l5x.controller.add_ons[0]);
    assert_eq!(
        names(&ours.parameters, |t| &t.name),
        names(&theirs.parameters, |t| &t.name)
    );
    assert_eq!(ours.parameters.len(), 10);
    assert_eq!(
        names(&ours.local_tags, |t| &t.name),
        names(&theirs.local_tags, |t| &t.name)
    );
    for (a, b) in ours.parameters.iter().zip(&theirs.parameters) {
        assert_eq!(a.usage, b.usage, "{}", a.name);
        if b.kind != TagKind::Alias {
            assert_eq!(
                (&a.data_type, &a.dimensions),
                (&b.data_type, &b.dimensions),
                "{}",
                a.name
            );
        }
    }
    // Every module of the export is in the project file, which has two more.
    let ours = names(&acd.controller.modules, |m| &m.name);
    for module in &l5x.controller.modules {
        assert!(ours.contains(&module.name), "{}", module.name);
    }
    assert_eq!(ours.len(), l5x.controller.modules.len() + 1);
}

/// A Logix Designer v37 export made by the project's own build from the
/// project file of the same commit: every rung as written, the same logic
/// routine by routine, and every rung comment on its rung.
#[test]
fn cicd_v37_equals_its_export() {
    let as_written = |text: &str| text.to_string();
    assert_eq!(assert_same_rung_text(CICD_ACD, CICD_L5X, 6, as_written), 18);
    let acd = read_acd(&fixture(CICD_ACD));
    let l5x = read_l5x(&fixture(CICD_L5X));
    assert_eq!(assert_same_logic(&acd, &l5x, &[]), 6);
    let comments = |project: &Project| -> Vec<(String, String, u32, String)> {
        let mut found = Vec::new();
        for program in &project.controller.programs {
            for routine in &program.routines {
                let RoutineBody::Rungs(rungs) = &routine.body else {
                    panic!("{} is ladder", routine.name)
                };
                for rung in rungs {
                    if let Some(comment) = &rung.comment {
                        found.push((
                            program.name.clone(),
                            routine.name.clone(),
                            rung.number,
                            comment.clone(),
                        ));
                    }
                }
            }
        }
        found.sort();
        found
    };
    assert_eq!(comments(&acd), comments(&l5x));
    assert!(comments(&acd).len() >= 4);
    assert_eq!(names(&acd.controller.programs, |p| &p.name).len(), 4);
    assert_eq!(acd.controller.tasks.len(), l5x.controller.tasks.len());
    assert!(!codes(&acd).contains(&"untested-version"));
}

#[test]
fn reading_is_repeatable() {
    for path in [AOILAB_ACD, CONVEYOR_ACD, LOGIXDB_ACD] {
        let bytes = fixture(path);
        let (a, b) = (read_acd(&bytes), read_acd(&bytes));
        assert_eq!(a.fingerprint(), b.fingerprint(), "{path}");
        assert_eq!(a, b, "{path}");
    }
}

/// What an export says about a task, a program and its tags beside the
/// logic, for every pair in the repository: descriptions, the main routine,
/// and the type, period and watchdog of a task. Returns how many
/// descriptions and tasks were compared.
fn assert_same_settings(acd: &Project, l5x: &Project) -> (usize, usize) {
    let tidy = |text: &Option<String>| {
        text.as_deref()
            .unwrap_or("")
            .replace("\r\n", "\n")
            .trim()
            .to_string()
    };
    let mut descriptions = 0;
    let mut same_descriptions = |ours: &[Tag], theirs: &[Tag], place: &str| {
        for tag in theirs {
            // Only what the export describes: the LogixDb file was saved
            // after its export and describes one tag more.
            if let (Some(other), Some(_)) =
                (ours.iter().find(|t| t.name == tag.name), &tag.description)
            {
                assert_eq!(
                    tidy(&other.description),
                    tidy(&tag.description),
                    "{place} / {}",
                    tag.name
                );
                descriptions += 1;
            }
        }
    };
    same_descriptions(&acd.controller.tags, &l5x.controller.tags, "controller");
    for theirs in &l5x.controller.programs {
        let ours = program(acd, &theirs.name);
        same_descriptions(&ours.tags, &theirs.tags, &theirs.name);
        assert_eq!(ours.main_routine, theirs.main_routine, "{}", theirs.name);
        assert_eq!(
            tidy(&ours.description),
            tidy(&theirs.description),
            "{}",
            theirs.name
        );
    }
    for theirs in &l5x.controller.add_ons {
        let ours = acd
            .controller
            .add_ons
            .iter()
            .find(|a| a.name == theirs.name)
            .expect("the Add-On Instruction");
        same_descriptions(&ours.parameters, &theirs.parameters, &theirs.name);
        same_descriptions(&ours.local_tags, &theirs.local_tags, &theirs.name);
        assert_eq!(
            names(&ours.parameters, |t| &t.name),
            names(&theirs.parameters, |t| &t.name),
            "{}",
            theirs.name
        );
    }
    for theirs in &l5x.controller.tasks {
        let ours = acd
            .controller
            .tasks
            .iter()
            .find(|t| t.name == theirs.name)
            .expect("the task");
        assert_eq!(
            (
                &ours.kind,
                &ours.rate,
                &ours.watchdog,
                tidy(&ours.description)
            ),
            (
                &theirs.kind,
                &theirs.rate,
                &theirs.watchdog,
                tidy(&theirs.description)
            ),
            "{}",
            theirs.name
        );
    }
    (descriptions, l5x.controller.tasks.len())
}

#[test]
fn logixdb_v32_settings_and_descriptions_equal_the_export() {
    let acd = read_acd(&fixture(LOGIXDB_ACD));
    let l5x = read_l5x(&fixture(LOGIXDB_L5X));
    let (descriptions, tasks) = assert_same_settings(&acd, &l5x);
    assert!(descriptions >= 10, "{descriptions}");
    assert_eq!(tasks, 3);
}

#[test]
fn cicd_v37_settings_and_descriptions_equal_the_export() {
    let acd = read_acd(&fixture(CICD_ACD));
    let l5x = read_l5x(&fixture(CICD_L5X));
    let (_, tasks) = assert_same_settings(&acd, &l5x);
    assert!(tasks >= 1);
    assert!(acd
        .controller
        .programs
        .iter()
        .all(|p| p.main_routine.is_some()));
}

/// The save log's last save is the moment the export calls
/// `LastModifiedDate`, to the second, where the export was made of that
/// save. The file's own creation line is another machine's clock here (the
/// export's creation date is six hours off it), which is why neither is
/// given a zone.
#[test]
fn the_last_save_of_the_log_is_the_exports_last_modified_date() {
    let acd = read_acd(&fixture(CICD_ACD));
    let l5x = read_l5x(&fixture(CICD_L5X));
    let facts: Vec<_> = acd
        .source
        .dates
        .iter()
        .map(|date| {
            (
                date.kind,
                date.name.as_str(),
                date.written.as_str(),
                date.time.map(|time| time.to_string()),
            )
        })
        .collect();
    assert_eq!(
        facts,
        [
            (
                DateKind::Created,
                "Version.Log File Creation",
                "2025-02-20 09:15:57.680",
                Some("2025-02-20T09:15:57".to_string())
            ),
            (
                DateKind::Saved,
                "Version.Log last Saved",
                "2025-02-21 10:12:36.601",
                Some("2025-02-21T10:12:36".to_string())
            ),
        ]
    );
    let of = |project: &Project, kind: DateKind| {
        project
            .source
            .dates
            .iter()
            .find(|date| date.kind == kind)
            .and_then(|date| date.time)
    };
    assert_eq!(
        of(&l5x, DateKind::Modified)
            .map(|time| time.to_string())
            .as_deref(),
        Some("2025-02-21T10:12:36")
    );
    assert_eq!(of(&acd, DateKind::Saved), of(&l5x, DateKind::Modified));
    assert!(acd
        .source
        .dates
        .iter()
        .all(|date| date.time.is_some_and(|time| time.offset_minutes.is_none())));

    assert_eq!(acd.source.software.as_deref(), Some("RSLogix 5000"));
    assert_eq!(acd.source.software_version.as_deref(), Some("37.00"));
    assert_eq!(acd.controller.revision, l5x.controller.revision);
    // The file holds the controller type as numbers only, never as a
    // catalog number, so none is given.
    assert_eq!(acd.controller.processor, None);
    assert_eq!(
        acd.source
            .properties
            .get("device_ProductCode")
            .map(String::as_str),
        Some("168")
    );
}
