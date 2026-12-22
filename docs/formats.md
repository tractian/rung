# Formats

What each reader reads and what it keeps as text.

"Drawn" means ladder becomes rungs you can see and compare element by
element. Everything a reader could not read or read only in part is listed by
`rung open` under "Not read or read best-effort", for every file.

| Format | Read | Kept as text, not drawn |
|---|---|---|
| Rockwell L5X (`.L5X`) | Whole-controller and partial exports. Ladder drawn. Structured text. Tags, data types, Add-On Instructions, tasks, modules. Version 36 mnemonic renames are not reported as changes. | Function block diagrams, sequential function charts. Protected routines stay closed. |
| Rockwell ACD (`.ACD`) | Best-effort; the format has no public description. Programs, routines, ladder drawn, structured text, tags, data types, Add-On Instructions, which task runs which program, the path last used to reach the controller. Versions 21.03 to 24 store their logic encrypted: the structure is listed and the logic is shown as protected. | Function block diagrams (as the compiled list the file stores). Sequential function charts are not read. Not read: tag values, alias targets, task priority, module settings, safety marking. |
| PLCopen XML (`.xml`) | Both namespaces. POUs, data types, global variables, tasks. Ladder drawn when a network is a series/parallel circuit. Structured text and instruction list. | Function block diagrams, sequential function charts, and any ladder network that is not series/parallel. |
| TwinCAT 3 (`.TcPOU` and the other object files, project folders, archives `.tnzip` `.tszip` `.tpzip`) | POUs with actions, methods and properties; data types; global variable lists; interfaces; tasks. Structured text. Ladder drawn for the build-4026 editor, and for some shapes of the classic network editor. An archive is read as the project folder it holds. | Every other classic ladder network, function block diagrams, charts. |
| CODESYS project files (`.project`, `.library`, `.projectarchive`) | Best-effort; the format has no public description. Only projects saved without the "integrity check" setting, in the zip container: the project tree, POUs with methods, actions and properties, data types, interfaces, variable lists, tasks, devices, library references; declarations and structured text. Ladder and function block diagram networks drawn where the reader knows the stored shape, each such routine marked best-effort. A project saved with the integrity check (the default for new projects), an encrypted project or a compiled library is named as what it is and not read. | Every other ladder and function block diagram network (boxes with per-input flags, boxes holding structured text, commented-out networks), and instruction list, per network. CFC and SFC are named as present and not drawn. |
| Siemens TIA Portal (SimaticML `.xml`, `.scl`, `.awl`, `.db`, `.udt`, `.s7dcl`, version control workspaces) | Blocks with their interface, PLC data types, tag tables. LAD networks drawn. SCL as text. | FBD, GRAPH. STL as lines of text. SIMATIC SD (`.s7dcl`) ladder is kept as text. |
| Siemens TIA Portal project (the project folder with `System/PEData.plf`, `.zap13` to `.zap21`) | Best-effort; the format has no public specification. Rung reads the file format and doesn't use, modify or include any Siemens software. V14 to V21: blocks with their interface (members, start values, comments), PLC data types, tag tables, LAD networks drawn, SCL and STL as text. V13: project tree and block list. The saved state only. | FBD. Not read: GRAPH, CEM, ProDiag (the blocks are named in a warning), instruction versions, V13 logic, V11 and V12. Know-how-protected blocks are listed and stay closed. |
| Rung JSON (`.json`) | Rung's own form of its model. | |
| Zip archive (any name) | Whatever it holds of the formats above, one level of archive inside archive included. | |

A comparison between two files in different formats (an ACD and an L5X of the
same project, say) compares rungs, text lines and whatever both readers read.
A setting or detail that only one of the two readers reads is left out and
counted, and so are routines that are not drawn, which each reader keeps in
its own text form. The output starts by saying so. Two known cases still show
as changes between an ACD and its own export: a BOOL member of a data type
(the L5X calls it `BIT`), and an equipment phase (the ACD reader lists it as a
program). `docs/compare.md` says what the comparison's answers mean.
