//! Puts the pieces together: members to tables, tables to the neutral model.
//!
//! Tag usage, external access, the constant and alias marks, task schedules
//! and rung comments are stated as best-effort in the diagnostics.

use crate::audit::{Audit, NameCheck};
use crate::bytes::{u16_at, u32_at, utf16_until_nul};
use crate::comments::{routine_texts, Descriptions, RoutineText};
use crate::comps::{Comp, Comps, Rx};
use crate::container::{Container, MAX_MEMBERS};
use crate::dat;
use crate::error::AcdError;
use crate::info::{log_dates, quick_info, software_from_log, tag_info, QuickInfo, TagInfo};
use crate::nameless::{Nameless, StProblem};
use crate::regions::{region_map, Link, Links, Regions};
use crate::resolve::{references, resolve_in, Resolved};
use crate::xrefs::XRefs;
use rung_model::reader::ReadOptions;
use rung_model::{
    AddOn, Convention, DataType, DataTypeKind, Diagnostic, Language, Location, Module, OpaqueBlock,
    OpaqueReason, Program, Project, Routine, RoutineBody, Rung, SourceFormat, Tag, TagUsage, Task,
    TaskKind,
};
use rung_rockwell::{AddOnSignatures, Known, LogixInstructions};
use rung_safe::inflate::Budget;
use std::collections::{BTreeSet, HashMap, HashSet};

/// The reader id, as registered.
pub(crate) const READER_ID: &str = "rockwell-acd";

/// Major versions this reader knows. A file of any other version
/// is read with a warning.
pub(crate) const KNOWN_MAJORS: [u32; 6] = [32, 33, 34, 35, 36, 37];

const CLASS_CONTROLLER: u16 = 0x8E;
const ATTR_SETTINGS: u32 = 0x01;
const ATTR_FAULT_ROUTINE_OR_LINK: u32 = 0x66;
const ATTR_MAIN_ROUTINE: u32 = 0x12D;
/// Version 37 has no main routine attribute. Its program settings are eight
/// bytes longer and end with the main routine's own id and one more word.
/// A non-zero word is taken for nothing more than a sign of a fault routine.
const PROGRAM_MAIN_ROUTINE: usize = 4194;
const PROGRAM_SECOND_ROUTINE: usize = 4198;
const CLASS_TAG: u16 = 0x6B;

/// Offsets inside a task's settings attribute, in the shape versions 32 to
/// 37 write (4,372 bytes or a little more): the period and the watchdog in
/// microseconds, and a type byte. Priority is not read.
const TASK_RATE_US: usize = 4114;
const TASK_TYPE: usize = 4252;
const TASK_WATCHDOG_US: usize = 4272;
const TASK_SETTINGS_LEN: usize = 4372;
/// The path to the controller Logix Designer last kept in the project
/// (`AB_ETHIP-1\10.0.0.5\Backplane\0`), as UTF-16.
const ATTR_CONTROLLER_COMM_PATH: u32 = 0x6A;
const ATTR_TYPE_BUILT_IN: u32 = 0x67;
const ATTR_TYPE_MODULE_DEFINED: u32 = 0x69;
const ATTR_TYPE_STRING_FAMILY: u32 = 0x6C;

/// Offsets inside a tag's settings attribute.
const TAG_USAGE: usize = 0x20E;
/// Bits of the usage byte: 0x04 input, 0x08 output, both for in-out; 0x10
/// public (program) or local (Add-On Instruction); 0x20 required.
const USAGE_PARAMETER: u8 = 0x0C;
const USAGE_REQUIRED: u8 = 0x20;
const TAG_EXTERNAL_ACCESS: usize = 0x21E;
const TAG_CONSTANT: usize = 0x21F;
const TAG_SETTINGS_LEN: usize = 0x220;

/// Most diagnostics kept. A hostile file must not be able to fill memory
/// with messages about itself.
const MAX_DIAGNOSTICS: usize = 400;
/// Most distinct unknown instruction names remembered for the note about them.
const MAX_UNKNOWN_INSTRUCTIONS: usize = 1000;
/// Most scheduled programs read from one task.
const MAX_SCHEDULED: usize = 1024;

/// The logic text of one routine as stored in the file, references resolved.
/// This is what a Studio 5000 export carries in its `<Text>` and `<Line>`
/// elements, and what the tests compare with such exports.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RoutineListing {
    /// Program or Add-On Instruction name.
    pub owner: String,
    /// The owner is an Add-On Instruction.
    pub in_add_on: bool,
    /// Routine name.
    pub routine: String,
    /// `RLL`, `FBD`, `SFC`, `ST`, `Encrypted`, or `Unknown`.
    pub kind: String,
    /// Ladder rungs in order, each ending in `;`. A protected or missing
    /// rung is an empty string.
    pub rungs: Vec<String>,
    /// Structured text lines in order.
    pub lines: Vec<String>,
}

/// A project and the listing it was built from.
#[derive(Debug)]
pub(crate) struct Output {
    pub(crate) project: Project,
    pub(crate) listing: Vec<RoutineListing>,
    pub(crate) audit: Audit,
}

#[derive(Debug, Default)]
struct Diagnostics {
    list: Vec<Diagnostic>,
    dropped: usize,
}

impl Diagnostics {
    fn push(&mut self, diagnostic: Diagnostic) {
        if self.list.len() < MAX_DIAGNOSTICS {
            self.list.push(diagnostic);
        } else {
            self.dropped += 1;
        }
    }

    fn warning(&mut self, code: &str, location: Location, message: impl Into<String>) {
        self.push(Diagnostic::warning(code, location, message));
    }

    fn finish(mut self) -> Vec<Diagnostic> {
        if self.dropped > 0 {
            self.list.push(Diagnostic::warning(
                "diagnostics-cut",
                Location::project(),
                format!("{} more notes about this file were left out.", self.dropped),
            ));
        }
        self.list
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scope {
    Controller,
    Program,
    AddOn,
}

struct Tables {
    comps: Comps,
    regions: Regions,
    links: Option<Links>,
    fallback_order: HashMap<u32, Vec<u32>>,
    nameless: Option<Nameless>,
    texts: HashMap<(u32, u16), Vec<RoutineText>>,
    descriptions: Descriptions,
    tag_info: Option<TagInfo>,
    /// The older record of rung order, kept for the audit.
    region_map: Option<HashMap<u32, Vec<u32>>>,
    xrefs: Option<XRefs>,
    comps_stated: Option<u32>,
    comps_walked: usize,
    regions_stated: Option<u32>,
    regions_walked: usize,
}

#[derive(Debug, Default)]
struct Counts {
    tags: u64,
    tags_without_type: usize,
    odd_records: usize,
    comments_placed: usize,
    comments_unplaced: usize,
}

/// Reads a whole ACD from memory.
pub(crate) fn read(bytes: &[u8], options: &ReadOptions) -> Result<Output, AcdError> {
    if bytes.len() as u64 > options.max_file_bytes {
        return Err(AcdError::refused(format!(
            "the file is larger than the limit of {} bytes",
            options.max_file_bytes
        )));
    }
    let container = Container::open(bytes)?;
    let mut budget = Budget::new(MAX_MEMBERS, options.max_expanded_bytes);
    let mut diagnostics = Diagnostics::default();

    let comps_bytes = container.member("Comps.Dat", &mut budget)?.ok_or_else(|| {
        AcdError::malformed("the file has no Comps.Dat member, so there is no project in it")
    })?;
    let comps_stated = dat::stated_records(&comps_bytes);
    let comps_walked = dat::records(&comps_bytes)
        .filter(|r| matches!(r.magic, dat::MAGIC_FAFA | dat::MAGIC_FDFD))
        .count();
    let comps = Comps::parse(comps_bytes.into_owned());
    if comps.len() == 0 {
        return Err(AcdError::malformed("Comps.Dat holds no readable objects"));
    }

    // Everything else is optional: a member that is missing or will not
    // decompress costs what it holds and is said so, it does not fail the file.
    let mut optional = |name: &str, what: &str, diagnostics: &mut Diagnostics| -> Option<Vec<u8>> {
        match container.member(name, &mut budget) {
            Ok(Some(data)) => Some(data.into_owned()),
            Ok(None) => {
                diagnostics.warning(
                    "member-missing",
                    Location::project().with_detail(name),
                    format!("The file has no {name} member, so {what} could not be read."),
                );
                None
            }
            Err(error) => {
                diagnostics.push(Diagnostic::error(
                    "member-unreadable",
                    Location::project().with_detail(name),
                    format!("{error}, so {what} could not be read."),
                ));
                None
            }
        }
    };

    let quick = optional("QuickInfo.XML", "the software version and controller description", &mut diagnostics)
        .and_then(|data| match quick_info(&data) {
            Ok(info) => Some(info),
            Err(message) => {
                diagnostics.warning(
                    "member-unreadable",
                    Location::project().with_detail("QuickInfo.XML"),
                    format!("QuickInfo.XML could not be read ({message}), so the software version is not known."),
                );
                None
            }
        })
        .unwrap_or_default();
    let tags_xml = optional("TagInfo.XML", "descriptions and data type members", &mut diagnostics)
        .and_then(|data| match tag_info(&data) {
            Ok(info) => Some(info),
            Err(message) => {
                diagnostics.warning(
                    "member-unreadable",
                    Location::project().with_detail("TagInfo.XML"),
                    format!("TagInfo.XML could not be read ({message}), so descriptions and data type members are missing."),
                );
                None
            }
        });
    let regions_bytes = optional("SbRegion.Dat", "ladder rungs", &mut diagnostics);
    let regions_stated = regions_bytes.as_deref().and_then(dat::stated_records);
    let regions_walked = regions_bytes.as_deref().map_or(0, |data| {
        dat::records(data)
            .filter(|r| matches!(r.magic, dat::MAGIC_FAFA | dat::MAGIC_FDFD))
            .count()
    });
    let regions = regions_bytes
        .map(|data| Regions::parse(&data))
        .unwrap_or_default();
    let links = optional("RegnLink.Dat", "the order of rungs", &mut diagnostics).and_then(|data| {
        let links = Links::parse(&data);
        if links.is_none() {
            diagnostics.warning(
                "rung-order-fallback",
                Location::project().with_detail("RegnLink.Dat"),
                "RegnLink.Dat is not in the layout this reader knows. Rung order was taken from the older region map, which can miss rungs, and rung comments were not placed.",
            );
        }
        links
    });
    let nameless =
        optional("Nameless.Dat", "structured text", &mut diagnostics).map(Nameless::parse);
    let mut texts: HashMap<(u32, u16), Vec<RoutineText>> = HashMap::new();
    let mut descriptions = Descriptions::default();
    if let Some(data) = optional(
        "Comments.Dat",
        "rung comments and descriptions",
        &mut diagnostics,
    ) {
        let read = routine_texts(&data);
        descriptions = read.descriptions;
        if read.closed > 0 {
            diagnostics.warning(
                "protected-comments",
                Location::project().with_detail("Comments.Dat"),
                format!("{} rung comments or descriptions are stored encrypted (source-protected logic, or a file saved by versions 21 to 24). They are not read.", read.closed),
            );
        }
        for text in read.texts {
            texts
                .entry((text.owner_key, text.routine))
                .or_default()
                .push(text);
        }
    }
    let history = container
        .member("Version.Log", &mut budget)
        .ok()
        .flatten()
        .map(|data| String::from_utf8_lossy(&data).into_owned())
        .unwrap_or_default();
    // Versions up to 12 have no QuickInfo.XML; their save log names the version.
    let mut quick = quick;
    if quick.software.is_none() {
        quick.software = software_from_log(&history);
    }

    let map = comps
        .children(0)
        .find(|comp| comp.name == "Region Map")
        .map(|comp| region_map(comps.payload(comp)));
    let fallback_order = if links.is_none() {
        map.clone().unwrap_or_default()
    } else {
        HashMap::new()
    };
    // Read only for the audit; a file without it loses nothing.
    let xrefs = container
        .member("XRefs.Dat", &mut budget)
        .ok()
        .flatten()
        .and_then(|data| XRefs::parse(&data));

    let tables = Tables {
        comps,
        regions,
        links,
        fallback_order,
        nameless,
        texts,
        descriptions,
        tag_info: tags_xml,
        region_map: map,
        xrefs,
        comps_stated,
        comps_walked,
        regions_stated,
        regions_walked,
    };
    let mut builder = Builder {
        tables: &tables,
        diagnostics,
        counts: Counts::default(),
        listing: Vec::new(),
        instructions: LogixInstructions::new(),
        add_ons: AddOnSignatures::new(),
        unknown_instructions: BTreeSet::new(),
        placed: Vec::new(),
        root_name: String::new(),
        room: options.max_expanded_bytes,
        over: false,
    };
    let mut project = builder.project(&quick, container.build, &history)?;
    if builder.over {
        return Err(AcdError::refused(format!(
            "the project put together from the file's tables is larger than the limit of {} bytes",
            options.max_expanded_bytes
        )));
    }
    builder.closing_notes(&quick, &container);
    let audit = builder.audit(&project, &quick);
    project.diagnostics = builder.diagnostics.finish();
    Ok(Output {
        project,
        listing: builder.listing,
        audit,
    })
}

struct Builder<'t> {
    tables: &'t Tables,
    diagnostics: Diagnostics,
    counts: Counts,
    listing: Vec<RoutineListing>,
    instructions: LogixInstructions,
    add_ons: AddOnSignatures,
    unknown_instructions: BTreeSet<String>,
    /// Every rung placed in a ladder routine: routine id, region id, and the
    /// object ids its stored text names. For the audit.
    placed: Vec<(u32, u32, Vec<u32>)>,
    root_name: String,
    /// Bytes the project may still be given from the tables. The members
    /// were held to the same limit when they were expanded, but the project
    /// is not bounded by them: one entry of a table (a rung, a description,
    /// the members of a type) can be named by any number of others and is
    /// copied for each, and a reference of three bytes is written as a name.
    /// So every copy is counted, and so is every entry looked at for an
    /// object that shares it with others.
    room: u64,
    /// Set when the project did not fit. It is then not returned.
    over: bool,
}

fn by_name<T>(items: &mut [T], name: impl Fn(&T) -> &str) {
    items.sort_by_cached_key(|item| name(item).to_lowercase());
}

/// Microseconds as the milliseconds an export writes: `10`, `0.5`.
fn milliseconds(microseconds: u32) -> String {
    let (whole, part) = (microseconds / 1000, microseconds % 1000);
    if part == 0 {
        whole.to_string()
    } else {
        format!("{whole}.{part:03}")
            .trim_end_matches('0')
            .to_string()
    }
}

/// What the members `TagInfo.XML` lists for a type take as members of a
/// data type of the project.
fn listed_bytes(info: &crate::info::TypeInfo) -> usize {
    let text = |text: &Option<String>| text.as_ref().map_or(0, String::len);
    let members: usize = info
        .members
        .iter()
        .map(|member| {
            size_of::<Tag>()
                + member.name.len()
                + member.data_type.len()
                + text(&member.dimensions)
                + text(&member.description)
        })
        .sum();
    members + text(&info.description)
}

fn object_id(value: Option<&[u8]>) -> Option<u32> {
    u32_at(value?, 0).filter(|id| *id != 0 && *id != u32::MAX)
}

impl<'t> Builder<'t> {
    /// Counts `bytes` against what the project may still take. False when
    /// they do not fit: nothing more fits then, and the reading has failed.
    fn charge(&mut self, bytes: usize) -> bool {
        match self.room.checked_sub(bytes as u64) {
            Some(left) => self.room = left,
            None => self.give_up(),
        }
        !self.over
    }

    /// Records that the project did not fit.
    fn give_up(&mut self) {
        self.room = 0;
        self.over = true;
    }

    /// A text of the tables, copied for the project when it fits.
    fn copied(&mut self, text: Option<&str>) -> Option<String> {
        text.filter(|text| self.charge(text.len()))
            .map(str::to_string)
    }

    /// Stored text with its references written as names. It is counted as
    /// the longer of the two: names can be shorter than the references to
    /// them, and the stored text was gone through all the same. `None` when
    /// it does not fit.
    fn resolved(&mut self, text: &str, home: Option<u32>) -> Option<Resolved> {
        let Some(resolved) = resolve_in(text, &self.tables.comps, home, self.room) else {
            self.give_up();
            return None;
        };
        self.charge(resolved.text.len().max(text.len()))
            .then_some(resolved)
    }

    fn objects(&self, owner: u32, collection: &str) -> Vec<&'t Comp> {
        let tables: &'t Tables = self.tables;
        tables
            .comps
            .members(owner, collection)
            .into_iter()
            .filter(|comp| comp.is_object())
            .collect()
    }

    fn rx_of(&mut self, comp: &'t Comp) -> Option<Rx<'t>> {
        let tables: &'t Tables = self.tables;
        let rx = tables.comps.rx(comp);
        if rx.as_ref().is_none_or(|rx| !rx.attrs_ok) {
            self.counts.odd_records += 1;
        }
        rx
    }

    fn project(
        &mut self,
        quick: &QuickInfo,
        build: u32,
        history: &str,
    ) -> Result<Project, AcdError> {
        let comps = &self.tables.comps;
        let root = comps
            .children(0)
            .find(|comp| {
                comps
                    .rx(comp)
                    .is_some_and(|rx| rx.class == CLASS_CONTROLLER)
            })
            .ok_or_else(|| AcdError::malformed("Comps.Dat holds no controller object"))?;

        self.root_name.clone_from(&root.name);
        let mut project = Project::new(SourceFormat::RockwellAcd, Convention::Rockwell, READER_ID);
        let (software, version) = match quick.software.as_deref() {
            Some(text) => match (quick.version(), text.rsplit_once(' ')) {
                (Some(version), Some((product, _))) => {
                    (Some(product.to_string()), Some(version.to_string()))
                }
                _ => (Some(text.to_string()), None),
            },
            None => (None, None),
        };
        project.source.software = software;
        project.source.software_version = version;
        let saves: Vec<&str> = history
            .lines()
            .map(str::trim)
            .filter(|line| line.contains(": Saved"))
            .collect();
        project.source.omitted.timestamps = saves.len() as u64;
        // The first save marks where the project came from: two files with
        // the same one began as the same project.
        if let Some(first) = saves.first() {
            project
                .source
                .properties
                .insert("first_saved".into(), (*first).to_string());
        }
        if let Some(last) = saves.last() {
            project
                .source
                .properties
                .insert("last_saved".into(), (*last).to_string());
        }
        project.source.dates = log_dates(history);
        project
            .source
            .properties
            .insert("build".into(), build.to_string());
        for (key, value) in &quick.identity {
            project
                .source
                .properties
                .insert(format!("device_{key}"), value.clone());
        }

        // Named as the L5X names it. Shown with the file, never compared.
        let comm_path = comps
            .rx(root)
            .and_then(|rx| rx.attr(ATTR_CONTROLLER_COMM_PATH))
            .map(utf16_until_nul)
            .filter(|path| path.contains('\\'));
        if let Some(path) = comm_path {
            project.source.properties.insert("CommPath".into(), path);
        }

        let controller = &mut project.controller;
        controller.name = quick.name.clone().unwrap_or_else(|| root.name.clone());
        controller.description = quick.description.clone();
        controller.revision = quick.revision();

        controller.data_types = self.data_types(root.id);
        controller.tags = self
            .tags(root.id, Scope::Controller, "")
            .into_iter()
            .map(|(tag, _)| tag)
            .collect();
        by_name(&mut controller.tags, |tag| &tag.name);

        // A call names the instance and then the required parameters, so the
        // interfaces are read before any rung is parsed.
        let add_ons = self.objects(root.id, "RxUDIDefinitionCollection");
        let mut interfaces = Vec::with_capacity(add_ons.len());
        for comp in &add_ons {
            let tags = self.tags(comp.id, Scope::AddOn, &comp.name);
            let required = tags
                .iter()
                .filter(|(_, bits)| bits & USAGE_PARAMETER != 0 && bits & USAGE_REQUIRED != 0)
                .map(|(tag, _)| (tag.name.clone(), tag.usage.clone()))
                .collect();
            self.add_ons.define(&comp.name, required);
            interfaces.push(tags);
        }
        for (comp, tags) in add_ons.into_iter().zip(interfaces) {
            let add_on = self.add_on(comp, tags);
            controller.add_ons.push(add_on);
        }
        by_name(&mut controller.add_ons, |add_on| &add_on.name);

        let mut program_by_comment: HashMap<u16, String> = HashMap::new();
        for comp in self.objects(root.id, "RxProgramCollection") {
            let (program, comment_id) = self.program(comp);
            if let Some(id) = comment_id {
                program_by_comment
                    .entry(id)
                    .or_insert_with(|| program.name.clone());
            }
            controller.programs.push(program);
        }
        by_name(&mut controller.programs, |program| &program.name);

        for comp in self.objects(root.id, "RxTaskCollection") {
            let task = self.task(comp, &program_by_comment);
            controller.tasks.push(task);
        }
        by_name(&mut controller.tasks, |task| &task.name);

        for comp in self.objects(root.id, "RxMapDeviceCollection") {
            let description = comps
                .rx(comp)
                .and_then(|rx| self.tables.descriptions.of(rx.comment_key()));
            let description = self.copied(description);
            controller.modules.push(Module {
                name: comp.name.clone(),
                description,
                ..Module::default()
            });
        }
        by_name(&mut controller.modules, |module| &module.name);

        project.source.omitted.tag_values = self.counts.tags;
        self.listing.sort_by_cached_key(|l| {
            (
                l.in_add_on,
                l.owner.to_lowercase(),
                l.routine.to_lowercase(),
            )
        });
        Ok(project)
    }

    fn data_types(&mut self, controller: u32) -> Vec<DataType> {
        let tables: &'t Tables = self.tables;
        let comps = &tables.comps;
        let mut out = Vec::new();
        let mut without_members = 0usize;
        for comp in comps.members(controller, "RxDataTypeCollection") {
            let Some(rx) = comps.rx(comp) else { continue };
            // Only types the user defined: not built in, not defined by a module.
            let Some(built_in) = rx.attr(ATTR_TYPE_BUILT_IN).and_then(|v| u32_at(v, 0)) else {
                continue;
            };
            let module_defined = rx
                .attr(ATTR_TYPE_MODULE_DEFINED)
                .and_then(|v| u32_at(v, 0))
                .unwrap_or(0);
            if built_in & 0x03 != 0
                || module_defined != 0
                || comp.name.contains(':')
                || comp.name.is_empty()
            {
                continue;
            }
            let string_family =
                rx.attr(ATTR_TYPE_STRING_FAMILY).and_then(|v| u32_at(v, 0)) == Some(1);
            let mut data_type = DataType {
                name: comp.name.clone(),
                kind: if string_family {
                    DataTypeKind::String
                } else {
                    DataTypeKind::Struct
                },
                ..DataType::default()
            };
            match tables
                .tag_info
                .as_ref()
                .and_then(|info| info.types.get(&comp.name))
            {
                // Several types of one name are each given these members.
                Some(info) if self.charge(listed_bytes(info)) => {
                    data_type.description = info.description.clone();
                    data_type.members = info
                        .members
                        .iter()
                        .map(|member| Tag {
                            name: member.name.clone(),
                            data_type: member.data_type.clone(),
                            dimensions: member.dimensions.clone(),
                            description: member.description.clone(),
                            usage: TagUsage::Member,
                            ..Tag::default()
                        })
                        .collect();
                }
                Some(_) => {}
                None => {
                    without_members += 1;
                    data_type.members = comps
                        .members(comp.id, "RxTypeMemberCollection")
                        .into_iter()
                        .map(|member| Tag {
                            name: member.name.clone(),
                            usage: TagUsage::Member,
                            ..Tag::default()
                        })
                        .collect();
                }
            }
            out.push(data_type);
        }
        if without_members > 0 {
            self.diagnostics.push(Diagnostic::error(
                "datatype-members",
                Location::project(),
                format!("{without_members} data types are listed with member names only; the types of their members could not be read."),
            ));
        }
        by_name(&mut out, |data_type| &data_type.name);
        out
    }

    /// Tags of one scope in file order, each with its usage bits.
    fn tags(&mut self, owner: u32, scope: Scope, owner_name: &str) -> Vec<(Tag, u8)> {
        let tables: &'t Tables = self.tables;
        let comps = &tables.comps;
        let descriptions = &tables.descriptions;
        // The descriptions `TagInfo.XML` gives the members of an Add-On
        // Instruction, by name. Instructions of one name each look at them.
        let mut listed: HashMap<&str, Option<&str>> = HashMap::new();
        let members = tables
            .tag_info
            .as_ref()
            .filter(|_| scope == Scope::AddOn)
            .and_then(|info| info.types.get(owner_name))
            .map_or(&[][..], |info| info.members.as_slice());
        if self.charge(size_of_val(members)) {
            for member in members {
                listed
                    .entry(member.name.as_str())
                    .or_insert(member.description.as_deref());
            }
        }
        let owner_key = comps
            .get(owner)
            .and_then(|comp| comps.rx(comp))
            .map(|rx| rx.comment_key());
        let mut out = Vec::new();
        let mut own_ids = Vec::new();
        for comp in comps.members(owner, "RxTagCollection") {
            // Names Logix makes up for its own bookkeeping, and module tags.
            let internal = comp.name.is_empty()
                || comp.name.starts_with('$')
                || comp.name.starts_with("__")
                || comp.name.starts_with('&');
            if internal {
                continue;
            }
            let Some(rx) = comps.rx(comp) else { continue };
            if rx.class & 0x8000 != 0 {
                continue;
            }
            self.counts.tags += 1;
            let mut tag = Tag {
                name: comp.name.clone(),
                ..Tag::default()
            };
            match u32_at(rx.main, 28).and_then(|id| comps.name(id)) {
                Some(name) => tag.data_type = name.to_string(),
                None => self.counts.tags_without_type += 1,
            }
            let dims: Vec<String> = [12usize, 16, 20]
                .iter()
                .filter_map(|offset| u32_at(rx.main, *offset))
                .filter(|size| *size != 0)
                .map(|size| size.to_string())
                .collect();
            if !dims.is_empty() {
                tag.dimensions = Some(dims.join(" "));
            }
            let mut usage_bits = 0u8;
            match rx
                .attr(ATTR_SETTINGS)
                .filter(|settings| settings.len() >= TAG_SETTINGS_LEN)
            {
                Some(settings) => {
                    usage_bits = settings.get(TAG_USAGE).copied().unwrap_or(0);
                    tag.external_access = match settings.get(TAG_EXTERNAL_ACCESS) {
                        Some(0) => Some("Read/Write".to_string()),
                        Some(2) => Some("Read Only".to_string()),
                        Some(3) => Some("None".to_string()),
                        _ => None,
                    };
                    tag.constant = settings.get(TAG_CONSTANT) == Some(&1);
                    tag.usage = match (usage_bits & USAGE_PARAMETER, usage_bits & 0x10 != 0, scope)
                    {
                        (_, true, Scope::Program) => TagUsage::Other("Public".to_string()),
                        (0x04, _, _) => TagUsage::Input,
                        (0x08, _, _) => TagUsage::Output,
                        (0x0C, _, _) => TagUsage::InOut,
                        (_, _, Scope::AddOn) => TagUsage::Local,
                        _ => TagUsage::Unspecified,
                    };
                }
                None => self.counts.odd_records += 1,
            }
            // Attribute 0x66 is not the mark of an alias, produced or
            // consumed tag: it is on every tag of many files that have no
            // such tag, and nothing else in the record is known to say it.
            // The kind is left unsaid for every tag.
            // The description in Comments.Dat is the current one. TagInfo.XML
            // is asked when there is none: it can be older than the tree.
            let own_id = u16_at(rx.main, 2);
            let described = match (scope, owner_key, own_id) {
                (Scope::Controller, _, _) => descriptions.of(rx.comment_key()),
                (_, Some(key), Some(id)) => descriptions.within(key, CLASS_TAG, id),
                _ => None,
            };
            let described = described.or_else(|| {
                let info = tables.tag_info.as_ref()?;
                match scope {
                    Scope::Controller => info.controller_tags.get(&comp.name).map(String::as_str),
                    Scope::Program => info
                        .program_tags
                        .get(&(owner_name.to_string(), comp.name.clone()))
                        .map(String::as_str),
                    Scope::AddOn => listed.get(comp.name.as_str()).copied().flatten(),
                }
            });
            tag.description = self.copied(described);
            own_ids.push(own_id.unwrap_or(u16::MAX));
            out.push((tag, usage_bits));
        }
        if scope == Scope::AddOn {
            // The tags of an Add-On Instruction are numbered in the order of
            // its interface, which file order does not always follow.
            let mut numbered: Vec<_> = own_ids.into_iter().zip(out).collect();
            numbered.sort_by_key(|(id, _)| *id);
            out = numbered.into_iter().map(|(_, tag)| tag).collect();
        }
        out
    }

    fn add_on(&mut self, comp: &'t Comp, tags: Vec<(Tag, u8)>) -> AddOn {
        let mut add_on = AddOn {
            name: comp.name.clone(),
            ..AddOn::default()
        };
        add_on.description = self
            .tables
            .tag_info
            .as_ref()
            .and_then(|info| info.types.get(&comp.name))
            .and_then(|info| info.description.clone());
        for (tag, usage_bits) in tags {
            if usage_bits & USAGE_PARAMETER != 0 {
                add_on.parameters.push(tag);
            } else {
                add_on.local_tags.push(tag);
            }
        }
        let owner_key = self.rx_of(comp).map(|rx| rx.comment_key());
        add_on.routines = self.routines(comp, owner_key, true);
        add_on.protected = add_on.routines.iter().any(Routine::is_protected);
        add_on
    }

    fn program(&mut self, comp: &'t Comp) -> (Program, Option<u16>) {
        let tables: &'t Tables = self.tables;
        let comps = &tables.comps;
        let mut program = Program::new(comp.name.clone());
        let mut owner_key = None;
        let mut comment_id = None;
        let mut main_own_id = None;
        let mut second_routine = false;
        if let Some(rx) = self.rx_of(comp) {
            owner_key = Some(rx.comment_key());
            comment_id = Some(rx.comment_id);
            program.description = self.copied(tables.descriptions.of(rx.comment_key()));
            program.main_routine = object_id(rx.attr(ATTR_MAIN_ROUTINE))
                .and_then(|id| comps.name(id))
                .map(str::to_string);
            let settings = rx.attr(ATTR_SETTINGS).unwrap_or(&[]);
            if program.main_routine.is_none() {
                main_own_id = u32_at(settings, PROGRAM_MAIN_ROUTINE)
                    .and_then(|id| u16::try_from(id).ok())
                    .filter(|id| *id != 0);
            }
            second_routine = u32_at(settings, PROGRAM_SECOND_ROUTINE).is_some_and(|id| id != 0);
            program.fault_routine = object_id(rx.attr(ATTR_FAULT_ROUTINE_OR_LINK))
                .and_then(|id| comps.name(id))
                .map(str::to_string);
        }
        program.tags = self
            .tags(comp.id, Scope::Program, &comp.name)
            .into_iter()
            .map(|(tag, _)| tag)
            .collect();
        by_name(&mut program.tags, |tag| &tag.name);
        program.routines = self.routines(comp, owner_key, false);
        if let Some(own_id) = main_own_id {
            program.main_routine = self
                .objects(comp.id, "RxRoutineCollection")
                .into_iter()
                .find(|routine| {
                    comps
                        .rx(routine)
                        .is_some_and(|rx| u16_at(rx.main, 2) == Some(own_id))
                })
                .map(|routine| routine.name.clone());
            if second_routine {
                self.diagnostics.push(Diagnostic::warning(
                    "fault-routine-not-read",
                    Location::program(comp.name.clone()),
                    "This program names a second routine after its main routine, most likely a fault routine. This reader does not know where this version keeps it, so it is not shown.",
                ));
            }
        }
        (program, comment_id)
    }

    fn task(&mut self, comp: &'t Comp, programs: &HashMap<u16, String>) -> Task {
        // The kind is "unknown" unless the settings are in the shape whose
        // offsets are known.
        let mut task = Task {
            name: comp.name.clone(),
            kind: TaskKind::Other("unknown".to_string()),
            ..Task::default()
        };
        let Some(rx) = self.rx_of(comp) else {
            return task;
        };
        task.description = self.copied(self.tables.descriptions.of(rx.comment_key()));
        let Some(settings) = rx.attr(ATTR_SETTINGS) else {
            return task;
        };
        let count = usize::from(u16_at(settings, 0).unwrap_or(0)).min(MAX_SCHEDULED);
        for index in 0..count {
            let Some(id) = u32_at(settings, 2 + index * 4) else {
                break;
            };
            let name = u16::try_from(id).ok().and_then(|id| programs.get(&id));
            if let Some(name) = self.copied(name.map(String::as_str)) {
                task.programs.push(name);
            }
        }
        let kind = match settings
            .get(TASK_TYPE)
            .filter(|_| settings.len() >= TASK_SETTINGS_LEN)
        {
            Some(1) => Some(TaskKind::Event),
            Some(2) => Some(TaskKind::Periodic),
            Some(4) => Some(TaskKind::Continuous),
            _ => None,
        };
        if let Some(kind) = kind {
            // A continuous task has no period; an export gives it none.
            if kind != TaskKind::Continuous {
                task.rate = u32_at(settings, TASK_RATE_US).map(milliseconds);
            }
            task.watchdog = u32_at(settings, TASK_WATCHDOG_US).map(milliseconds);
            task.kind = kind;
        }
        task
    }

    fn routines(&mut self, owner: &Comp, owner_key: Option<u32>, in_add_on: bool) -> Vec<Routine> {
        let mut out = Vec::new();
        for comp in self.objects(owner.id, "RxRoutineCollection") {
            // Nothing more fits: the routines left are not gone through.
            if self.over {
                break;
            }
            let routine = self.routine(owner, owner_key, in_add_on, comp);
            out.push(routine);
        }
        by_name(&mut out, |routine| &routine.name);
        out
    }

    fn routine(
        &mut self,
        owner: &Comp,
        owner_key: Option<u32>,
        in_add_on: bool,
        comp: &'t Comp,
    ) -> Routine {
        let location = Location::routine(owner.name.clone(), comp.name.clone());
        let (code, own_id) = match self.rx_of(comp) {
            // The 56-byte main record of version 2 has no language word:
            // every routine of that version is ladder.
            Some(rx) if rx.main.len() < 60 => (Some(1), u16_at(rx.main, 2)),
            Some(rx) => (u16_at(rx.main, 0x30), u16_at(rx.main, 2)),
            None => (None, None),
        };
        let tables: &'t Tables = self.tables;
        let texts: &[RoutineText] = match (owner_key, own_id) {
            (Some(key), Some(id)) => tables.texts.get(&(key, id)).map_or(&[], Vec::as_slice),
            _ => &[],
        };
        // Routines that state the same owner and id are each handed these
        // texts and each go through them, so going through them is counted.
        let texts = if self.charge(size_of_val(texts)) {
            texts
        } else {
            &[]
        };
        let mut listing = RoutineListing {
            owner: owner.name.clone(),
            in_add_on,
            routine: comp.name.clone(),
            ..RoutineListing::default()
        };
        let mut routine = match code {
            Some(1) => self.ladder(comp, texts, &location, &mut listing),
            Some(2) => self.graphical(comp, Language::FunctionBlock, "FBD", &location),
            Some(3) => self.graphical(comp, Language::SequentialChart, "SFC", &location),
            Some(4) => self.structured_text(comp, &location, &mut listing),
            Some(5) => self.external(comp, &location),
            Some(6) => {
                self.diagnostics.warning(
                    "protected-routine",
                    location.clone(),
                    "This routine is source-protected. It is listed as protected and its content is not read.",
                );
                Routine::opaque(
                    comp.name.clone(),
                    Language::Other("encrypted".to_string()),
                    OpaqueBlock::new("Encrypted", OpaqueReason::Protected, ""),
                )
            }
            other => {
                self.diagnostics.push(Diagnostic::error(
                    "routine-type-unknown",
                    location.clone(),
                    match other {
                        Some(code) => format!("The routine has type code {code}, which this reader does not know. Its content was not read."),
                        None => "The routine's record is too short to say what language it is in. Its content was not read.".to_string(),
                    },
                ));
                Routine::opaque(
                    comp.name.clone(),
                    Language::Other("unknown".to_string()),
                    OpaqueBlock::new("Unknown", OpaqueReason::Unrecognised, ""),
                )
            }
        };
        let kind = match code {
            Some(1) => "RLL",
            Some(2) => "FBD",
            Some(3) => "SFC",
            Some(4) => "ST",
            Some(5) => "External",
            Some(6) => "Encrypted",
            _ => "Unknown",
        };
        routine.source_language = Some(kind.to_string());
        let description = texts
            .iter()
            .find(|text| text.rung_key.is_none() && !text.text.is_empty());
        routine.description = description
            .filter(|text| self.charge(text.text.len()))
            .map(|text| rung_model::text::normalize_newlines(&text.text));
        listing.kind = kind.to_string();
        self.listing.push(listing);
        routine
    }

    /// Whether the routine's own record, or its owner's, is stored encrypted.
    fn closed_owner(&self, routine: &Comp) -> bool {
        let comps = &self.tables.comps;
        let closed = |comp: &Comp| comps.rx(comp).is_some_and(|rx| rx.encrypted);
        closed(routine)
            || self
                .home(routine)
                .and_then(|id| comps.get(id))
                .is_some_and(closed)
    }

    /// The program or Add-On Instruction a routine belongs to.
    fn home(&self, routine: &Comp) -> Option<u32> {
        let collection = self.tables.comps.get(routine.parent)?;
        Some(collection.parent)
    }

    fn chain(&self, owner: u32) -> Vec<Link> {
        match &self.tables.links {
            Some(links) => links.chain(owner),
            None => self
                .tables
                .fallback_order
                .get(&owner)
                .into_iter()
                .flatten()
                .map(|region| Link {
                    region: *region,
                    key: 0,
                })
                .collect(),
        }
    }

    fn ladder(
        &mut self,
        comp: &Comp,
        texts: &[RoutineText],
        location: &Location,
        listing: &mut RoutineListing,
    ) -> Routine {
        let chain = self.chain(comp.id);
        let home = self.home(comp);
        let mut rungs: Vec<Rung> = Vec::with_capacity(chain.len());
        let mut protected = 0usize;
        for (number, link) in chain.iter().enumerate() {
            let number = u32::try_from(number).unwrap_or(u32::MAX);
            let here = location.clone().with_rung(number);
            let region = self.tables.regions.get(link.region);
            let stored_refs = region
                .and_then(|region| region.rung.as_deref())
                .map(references)
                .unwrap_or_default();
            // A region can be on the chains of any number of routines: its
            // text is written out for each of them.
            let resolved = match region.and_then(|region| region.rung.as_deref()) {
                Some(stored) => match self.resolved(stored, home) {
                    Some(resolved) => Some(resolved),
                    None => break,
                },
                None => None,
            };
            if !self.charge(size_of_val(stored_refs.as_slice())) {
                break;
            }
            self.placed.push((comp.id, link.region, stored_refs));
            let rung = match resolved {
                Some(resolved) => {
                    if resolved.unresolved > 0 {
                        self.diagnostics.warning(
                            "unresolved-reference",
                            here.clone(),
                            format!("{} tag references in this rung point at objects that are not in the file. They are shown as stored.", resolved.unresolved),
                        );
                    }
                    let (table, add_ons) = (&self.instructions, &self.add_ons);
                    let unknown = &mut self.unknown_instructions;
                    let parsed =
                        rung_rockwell::parse_rung_with(&resolved.text, |mnemonic, operands| {
                            let (instruction, known) = table.build(mnemonic, operands, add_ons);
                            if known == Known::Unknown && unknown.len() < MAX_UNKNOWN_INSTRUCTIONS {
                                unknown.insert(mnemonic.to_string());
                            }
                            instruction
                        });
                    let rung = match parsed {
                        Ok(tree) => Rung::ladder(number, tree),
                        Err(error) => {
                            self.diagnostics.warning(
                                "rung-not-parsed",
                                here,
                                format!("The rung text could not be understood ({error}). It is kept as text."),
                            );
                            Rung::opaque(
                                number,
                                OpaqueBlock::new("RLL", OpaqueReason::Unrecognised, &resolved.text),
                            )
                        }
                    };
                    listing.rungs.push(resolved.text);
                    rung
                }
                None if region.is_some_and(|region| region.protected) => {
                    protected += 1;
                    listing.rungs.push(String::new());
                    Rung::opaque(number, OpaqueBlock::new("RLL", OpaqueReason::Protected, ""))
                }
                None => {
                    self.diagnostics.push(Diagnostic::error(
                        "rung-missing",
                        here,
                        "The file lists this rung but holds no text for it.",
                    ));
                    listing.rungs.push(String::new());
                    Rung::opaque(
                        number,
                        OpaqueBlock::new("RLL", OpaqueReason::Unrecognised, ""),
                    )
                }
            };
            rungs.push(rung);
        }
        if protected > 0 {
            self.diagnostics.warning(
                "protected-routine",
                location.clone(),
                format!("{protected} rungs of this routine are source-protected. They are shown as protected and are not read."),
            );
        }
        if rungs.is_empty() {
            self.diagnostics.push(Diagnostic::info(
                "routine-empty",
                location.clone(),
                "The file holds no rungs for this ladder routine.",
            ));
        }

        // A comment names its rung by the key of the rung's link entry: the
        // one rung with that key, when there is one and no more.
        let mut rung_of_key: HashMap<u16, Option<usize>> = HashMap::new();
        for (index, link) in chain.iter().enumerate().filter(|(_, link)| link.key != 0) {
            rung_of_key
                .entry(link.key)
                .and_modify(|rung| *rung = None)
                .or_insert(Some(index));
        }
        for text in texts.iter().filter(|text| !text.text.is_empty()) {
            let Some(key) = text.rung_key else { continue };
            let target = rung_of_key
                .get(&key)
                .copied()
                .flatten()
                .and_then(|index| rungs.get_mut(index))
                .filter(|rung| rung.comment.is_none());
            match target.filter(|_| self.charge(text.text.len())) {
                Some(rung) => {
                    // Blank lines around a comment are dropped, as the L5X
                    // reader drops them: the file keeps them, the export
                    // shows them only as layout of its own text.
                    let comment = rung_model::text::normalize_newlines(&text.text);
                    let comment = comment.trim();
                    if !comment.is_empty() {
                        rung.comment = Some(comment.to_string());
                    }
                    self.counts.comments_placed += 1;
                }
                None => self.counts.comments_unplaced += 1,
            }
        }
        Routine::ladder(comp.name.clone(), rungs)
    }

    fn structured_text(
        &mut self,
        comp: &Comp,
        location: &Location,
        listing: &mut RoutineListing,
    ) -> Routine {
        let opaque = |reason: OpaqueReason| {
            Routine::opaque(
                comp.name.clone(),
                Language::StructuredText,
                OpaqueBlock::new("ST", reason, ""),
            )
        };
        let Some(nameless) = &self.tables.nameless else {
            self.diagnostics.push(Diagnostic::error(
                "st-not-read",
                location.clone(),
                "The structured text of this routine could not be read because Nameless.Dat is missing or unreadable.",
            ));
            return opaque(OpaqueReason::Unrecognised);
        };
        let home = self.home(comp);
        match nameless.structured_text(comp.id) {
            Ok(source) => {
                let mut unresolved = 0usize;
                let mut lines: Vec<String> = Vec::with_capacity(source.lines.len());
                for line in &source.lines {
                    let Some(resolved) = self.resolved(line, home) else {
                        break;
                    };
                    unresolved += resolved.unresolved;
                    lines.push(resolved.text.trim_end().to_string());
                }
                if unresolved > 0 {
                    self.diagnostics.warning(
                        "unresolved-reference",
                        location.clone(),
                        format!("{unresolved} tag references in this routine point at objects that are not in the file. They are shown as stored."),
                    );
                }
                if source.other_versions > 0 {
                    self.diagnostics.warning(
                        "online-edits",
                        location.clone(),
                        "The file holds more than one version of this routine's text (pending or test edits). The first is shown.",
                    );
                }
                listing.lines.clone_from(&lines);
                Routine {
                    name: comp.name.clone(),
                    language: Language::StructuredText,
                    body: RoutineBody::Text(lines),
                    ..Routine::default()
                }
            }
            // The routine of a source-protected Add-On Instruction: its
            // owner's record is stored encrypted and its text is not in the
            // clear. That is protected content, not text the reader lost.
            Err(StProblem::NotFound) if self.closed_owner(comp) => {
                self.diagnostics.warning(
                    "protected-routine",
                    location.clone(),
                    "This routine is source-protected. It is listed as protected and its content is not read.",
                );
                opaque(OpaqueReason::Protected)
            }
            Err(StProblem::NotFound) => {
                self.diagnostics.push(Diagnostic::error(
                    "st-not-read",
                    location.clone(),
                    "No structured text was found for this routine in the file.",
                ));
                opaque(OpaqueReason::Unrecognised)
            }
            Err(StProblem::LongLine) => {
                self.diagnostics.push(Diagnostic::error(
                    "st-not-read",
                    location.clone(),
                    "A line of this routine is 65,535 characters or longer and is stored in a way this reader does not know. The routine's text was not read.",
                ));
                opaque(OpaqueReason::Unrecognised)
            }
        }
    }

    /// An external routine: a call into a library outside the project. The
    /// file keeps one text region for it, holding the library and function
    /// names and an XML description. It is kept as stored, not as a rung.
    fn external(&mut self, comp: &Comp, location: &Location) -> Routine {
        let mut lines: Vec<String> = Vec::new();
        for link in self.chain(comp.id) {
            self.placed.push((comp.id, link.region, Vec::new()));
            let stored = self
                .tables
                .regions
                .get(link.region)
                .and_then(|region| region.rung.as_deref());
            if let Some(text) = self.copied(stored) {
                lines.push(text);
            }
        }
        self.diagnostics.warning(
            "external-routine",
            location.clone(),
            "This routine calls a library outside the project. Its declaration is kept as stored in the file; there is no logic to read.",
        );
        Routine::opaque(
            comp.name.clone(),
            Language::Other("external".to_string()),
            OpaqueBlock::new("External", OpaqueReason::Unsupported, &lines.join("\n")),
        )
    }

    /// Function block diagrams and sequential function charts. The drawing is
    /// not decoded. What is kept is the compiled instruction list the file
    /// stores for each sheet or chart, so that a logic change is at least seen.
    fn graphical(
        &mut self,
        comp: &Comp,
        language: Language,
        kind: &str,
        location: &Location,
    ) -> Routine {
        let mut lines: Vec<String> = Vec::new();
        let tables: &'t Tables = self.tables;
        if let (Some(nameless), Some(links)) = (&tables.nameless, &tables.links) {
            // An object can lie below more than one routine, and a region
            // on more than one chain: the walk and every text are counted.
            let below = nameless.descendants(comp.id);
            let below = if self.charge(size_of_val(below.as_slice())) {
                below
            } else {
                Vec::new()
            };
            'objects: for id in below {
                if !links.has(id) {
                    continue;
                }
                for link in links.chain(id) {
                    let compiled = tables
                        .regions
                        .get(link.region)
                        .and_then(|region| region.compiled.as_deref());
                    let Some(text) = compiled else { continue };
                    let Some(resolved) = self.resolved(text, None) else {
                        break 'objects;
                    };
                    lines.push(resolved.text);
                }
            }
        }
        // The file gives these no dependable order; sorting keeps the text
        // the same from one save to the next.
        lines.sort();
        let (code, what) = if kind == "FBD" {
            ("opaque-fbd", "Function block diagrams")
        } else {
            ("opaque-sfc", "Sequential function charts")
        };
        let message = if lines.is_empty() {
            format!("{what} are not drawn, and nothing of this routine's content could be read. Changes inside it will not be seen.")
        } else {
            format!("{what} are not drawn. This routine is kept as the compiled instruction list stored in the file (best-effort), so a logic change shows up, but not layout or wiring.")
        };
        self.diagnostics.warning(code, location.clone(), message);
        Routine::opaque(
            comp.name.clone(),
            language,
            OpaqueBlock::new(kind, OpaqueReason::Unsupported, &lines.join("\n")),
        )
    }

    /// Holds what was recovered against the file's second records.
    fn audit(&self, project: &Project, quick: &QuickInfo) -> Audit {
        let tables = self.tables;
        let mut audit = Audit {
            comps_stated: tables.comps_stated,
            comps_walked: tables.comps_walked,
            regions_stated: tables.regions_stated,
            regions_walked: tables.regions_walked,
            ..Audit::default()
        };
        let placed: HashSet<u32> = self.placed.iter().map(|(_, region, _)| *region).collect();
        let rung_ids: Vec<u32> = tables.regions.rung_ids().collect();
        audit.rung_regions = rung_ids.len();
        audit.rung_regions_placed = rung_ids.iter().filter(|id| placed.contains(id)).count();
        audit.rung_comments = tables
            .texts
            .values()
            .flatten()
            .filter(|text| text.rung_key.is_some() && !text.text.is_empty())
            .count();
        audit.rung_comments_placed = self.counts.comments_placed;
        audit.closed_regions = tables.regions.closed_ids().count();
        audit.closed_regions_placed = tables
            .regions
            .closed_ids()
            .filter(|id| placed.contains(id))
            .count();

        if let Some(xrefs) = &tables.xrefs {
            audit.xrefs_read = true;
            for (_, region, refs) in &self.placed {
                if refs.is_empty() {
                    continue;
                }
                audit.xref_rungs += 1;
                let listed = xrefs.of(*region);
                if !refs
                    .iter()
                    .all(|id| listed.is_some_and(|set| set.contains(id)))
                {
                    audit.xref_rungs_differ += 1;
                }
            }
            audit.xref_unplaced_rungs = rung_ids
                .iter()
                .filter(|id| !placed.contains(id) && xrefs.of(**id).is_some())
                .count();
        }

        fn check<T: std::hash::Hash + Eq + std::fmt::Debug>(
            what: &str,
            notes: &mut Vec<String>,
            tree: HashSet<T>,
            other: HashSet<T>,
        ) -> NameCheck {
            for name in tree.difference(&other).take(3) {
                notes.push(format!("{what} only in the tree: {name:?}"));
            }
            for name in other.difference(&tree).take(3) {
                notes.push(format!("{what} only in TagInfo.XML: {name:?}"));
            }
            NameCheck {
                both: tree.intersection(&other).count(),
                only_tree: tree.difference(&other).count(),
                only_other: other.difference(&tree).count(),
            }
        }
        if let Some(info) = &tables.tag_info {
            audit.tag_info_read = true;
            let controller = &project.controller;
            let mut notes = Vec::new();
            audit.controller_tags = check(
                "controller tag",
                &mut notes,
                controller
                    .tags
                    .iter()
                    .map(|tag| tag.name.as_str())
                    .collect(),
                // A module's own tags (`Local:1:I`) are listed in the XML but
                // belong to the module, not to the controller's tag list.
                info.controller_tag_names
                    .iter()
                    .map(String::as_str)
                    .filter(|name| !name.contains(':'))
                    .collect(),
            );
            audit.program_tags = check(
                "program tag",
                &mut notes,
                controller
                    .programs
                    .iter()
                    .flat_map(|p| {
                        p.tags
                            .iter()
                            .map(move |t| (p.name.as_str(), t.name.as_str()))
                    })
                    .collect(),
                info.program_tag_names
                    .iter()
                    .map(|(p, t)| (p.as_str(), t.as_str()))
                    .collect(),
            );
            let mut unused = Vec::new();
            audit.types = check(
                "type",
                &mut unused,
                controller
                    .data_types
                    .iter()
                    .map(|t| t.name.as_str())
                    .chain(controller.add_ons.iter().map(|a| a.name.as_str()))
                    .collect(),
                info.types.keys().map(String::as_str).collect(),
            );
            for note in notes {
                audit.example(note);
            }
        }

        if let (Some(map), Some(links)) = (&tables.region_map, &tables.links) {
            audit.region_map_read = !map.is_empty();
            let mut routines: Vec<u32> =
                self.placed.iter().map(|(routine, _, _)| *routine).collect();
            routines.dedup();
            let routines: HashSet<u32> = routines.into_iter().chain(map.keys().copied()).collect();
            for routine in routines {
                if !map.contains_key(&routine) && !links.has(routine) {
                    continue;
                }
                let chain: Vec<u32> = links
                    .chain(routine)
                    .iter()
                    .map(|link| link.region)
                    .collect();
                let other = map.get(&routine).map_or(&[][..], Vec::as_slice);
                if chain.is_empty() && other.is_empty() {
                    continue;
                }
                audit.region_map_routines += 1;
                if chain.len() != other.len() {
                    audit.region_map_count_differs += 1;
                    let rung = |id: &u32| tables.regions.get(*id).is_some_and(|r| r.rung.is_some());
                    audit.example(format!(
                        "region map: {:?} ({:08x}) chain {} ({} with rung text), map {} ({} with rung text), chain known {}",
                        tables.comps.name(routine).unwrap_or("?"), routine, chain.len(),
                        chain.iter().filter(|id| rung(id)).count(), other.len(),
                        other.iter().filter(|id| rung(id)).count(), links.has(routine)
                    ));
                } else if chain != other {
                    audit.region_map_order_differs += 1;
                    audit.example(format!(
                        "region map order: {:?}",
                        tables.comps.name(routine).unwrap_or("?")
                    ));
                }
            }
        }
        audit.encrypted_objects = tables.comps.encrypted();
        audit.legacy_layout = tables.comps.layout == Some(crate::comps::Layout::Legacy);
        audit.controller_name_agrees = quick.name.as_ref().map(|name| *name == self.root_name);
        audit
    }

    fn closing_notes(&mut self, quick: &QuickInfo, container: &Container<'_>) {
        let major = quick
            .version()
            .and_then(|v| v.split('.').next())
            .and_then(|m| m.parse::<u32>().ok());
        match (quick.version(), major) {
            (Some(version), Some(major)) if !KNOWN_MAJORS.contains(&major) => self.diagnostics.warning(
                "untested-version",
                Location::project(),
                format!("This file was saved by version {version}. That version is outside what this reader knows, so treat what is shown as best-effort."),
            ),
            (Some(_), Some(_)) => {}
            _ => self.diagnostics.warning(
                "untested-version",
                Location::project(),
                "The file does not say which version saved it, so treat what is shown as best-effort.",
            ),
        }
        if self.counts.odd_records > 0 {
            self.diagnostics.warning(
                "record-layout-unknown",
                Location::project(),
                format!("{} objects have records in a layout this reader does not know. Their settings (main routine, tag usage, access, schedule) were left out.", self.counts.odd_records),
            );
        }
        let encrypted = self.tables.comps.encrypted();
        if encrypted > 0 {
            self.diagnostics.push(Diagnostic::error(
                "encrypted-content",
                Location::project(),
                format!("{encrypted} objects of this project have their settings stored encrypted, as files saved by versions 21 to 24 do. The encrypted parts are not read: names and structure are shown, logic and settings are not."),
            ));
        }
        if !self.unknown_instructions.is_empty() {
            let names: Vec<&str> = self
                .unknown_instructions
                .iter()
                .take(20)
                .map(String::as_str)
                .collect();
            self.diagnostics.warning(
                "instruction-unknown",
                Location::project(),
                format!("{} instructions are not in the instruction table and are drawn as plain boxes: {}.", self.unknown_instructions.len(), names.join(", ")),
            );
        }
        if self.counts.tags_without_type > 0 {
            self.diagnostics.warning(
                "tag-type-unknown",
                Location::project(),
                format!(
                    "{} tags have a data type that could not be found in the file.",
                    self.counts.tags_without_type
                ),
            );
        }
        if self.counts.tags > 0 {
            self.diagnostics.push(Diagnostic::info(
                "tag-kind-not-read",
                Location::project(),
                "Alias, produced and consumed tags are not told apart from ordinary tags in an ACD, and what an alias points at is not read; every tag is listed as an ordinary tag.".to_string(),
            ));
        }
        if self.counts.comments_placed > 0 {
            self.diagnostics.push(Diagnostic::info(
                "rung-comments-best-effort",
                Location::project(),
                format!(
                    "{} rung comments were placed on their rungs. The placing is best-effort.",
                    self.counts.comments_placed
                ),
            ));
        }
        if self.counts.comments_unplaced > 0 {
            self.diagnostics.warning(
                "rung-comment-unplaced",
                Location::project(),
                format!(
                    "{} rung comments could not be matched to a rung and are not shown.",
                    self.counts.comments_unplaced
                ),
            );
        }
        let members = container.names().count();
        self.diagnostics.warning(
            "acd-best-effort",
            Location::project(),
            format!("An ACD is read best-effort ({members} members, {} objects, {} text regions, {} unnamed objects). Read: programs, routines, ladder rungs, structured text, tags with type and usage, user data types, Add-On Instructions, which task runs which program. Not read: tag values, alias and produced/consumed marks, task priority, module settings, program settings other than main and fault routine, Add-On Instruction revision, safety marking.",
                self.tables.comps.len(),
                self.tables.regions.len(),
                self.tables.nameless.as_ref().map_or(0, Nameless::len)),
        );
    }
}
