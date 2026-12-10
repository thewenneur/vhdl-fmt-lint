//! The Verilog modules of a project as the analysis has them, units like
//! the VHDL entities, with what each instantiates: for the design
//! hierarchy, the instance counts and the instance tree, which cross
//! from one language to the other.
//!
//! Made for one request, from what the project keeps of each file: no
//! file is read or walked. A project without Verilog files has none.

use std::cell::RefCell;

use rustc_hash::FxHashMap;
use vfl_sema::{DeclId, DeclKind, FileId, UnitId, foreign_key};
use vfl_verilog_syntax::summary::{Instance, Module};

use crate::world::World;

pub(crate) struct Modules<'w> {
    world: &'w World,
    /// The modules by their name as written: the first unit of each.
    by_name: FxHashMap<&'w str, UnitId>,
    /// The module each unit is, and its file in the project.
    by_unit: FxHashMap<UnitId, (usize, &'w Module)>,
    /// The instances a `bind` adds to a module, by the name of the
    /// module, with the file each is written in.
    binds: FxHashMap<&'w str, Vec<(usize, &'w Instance)>>,
    /// The VHDL entities looked up by name so far.
    entities: RefCell<FxHashMap<String, Option<UnitId>>>,
}

impl<'w> Modules<'w> {
    pub(crate) fn new(world: &'w World) -> Modules<'w> {
        let mut modules = Modules {
            world,
            by_name: FxHashMap::default(),
            by_unit: FxHashMap::default(),
            binds: FxHashMap::default(),
            entities: RefCell::default(),
        };
        let verilog = &world.project.verilog;
        if verilog.is_empty() {
            return modules;
        }
        let analysis = &world.analysis;
        for (unit, info) in analysis.units().iter().enumerate() {
            let file = &analysis.files()[info.file as usize];
            if file.foreign.is_none() {
                continue;
            }
            // A module is a unit of its file, in the order of the file.
            let index = world.project.verilog_index(&file.path);
            let module = index.and_then(|i| Some((i, verilog[i].modules.get(info.index)?)));
            if let Some((index, module)) = module {
                let unit = unit as UnitId;
                modules.by_name.entry(&module.name).or_insert(unit);
                modules.by_unit.insert(unit, (index, module));
            }
        }
        for (index, file) in verilog.iter().enumerate() {
            for bind in &file.binds {
                let bound = modules.binds.entry(&bind.target).or_default();
                bound.push((index, &bind.instance));
            }
        }
        modules
    }

    pub(crate) fn is_module(&self, unit: UnitId) -> bool {
        self.by_unit.contains_key(&unit)
    }

    /// The units that are modules, in the order of the analysis.
    pub(crate) fn units(&self) -> Vec<UnitId> {
        let mut units: Vec<UnitId> = self.by_unit.keys().copied().collect();
        units.sort_unstable();
        units
    }

    /// The analyzed file of the Verilog file `index` of the project.
    pub(crate) fn file(&self, index: usize) -> Option<FileId> {
        self.world
            .any_file_id(&self.world.project.verilog[index].path)
    }

    /// What the module `unit` instantiates, with the Verilog file each
    /// instance is written in: its own, or the one of a `bind`.
    pub(crate) fn instances(&self, unit: UnitId) -> Vec<(usize, &'w Instance)> {
        let Some(&(index, module)) = self.by_unit.get(&unit) else {
            return Vec::new();
        };
        let own = module.instances.iter().map(|i| (index, i));
        let bound = self.binds.get(module.name.as_str()).into_iter().flatten();
        own.chain(bound.copied()).collect()
    }

    /// The unit an instance in a module names: a module of that name,
    /// or else a VHDL entity, as VHDL compares names; and whether it is a
    /// module.
    pub(crate) fn resolve(&self, name: &str) -> Option<(UnitId, bool)> {
        if let Some(&unit) = self.by_name.get(name) {
            return Some((unit, true));
        }
        let key = foreign_key(name);
        if let Some(found) = self.entities.borrow().get(&key) {
            return found.map(|unit| (unit, false));
        }
        let analysis = &self.world.analysis;
        // The entities of the project before those of its libraries.
        let user = analysis.user_files().len();
        let entities = analysis.units().iter().enumerate().filter(|(_, info)| {
            let file = &analysis.files()[info.file as usize];
            info.kind == DeclKind::Entity
                && info.name == key
                && !file.builtin
                && file.foreign.is_none()
        });
        let found = entities
            .min_by_key(|(unit, info)| (info.file as usize >= user, *unit))
            .map(|(unit, _)| unit as UnitId);
        self.entities.borrow_mut().insert(key, found);
        found.map(|unit| (unit, false))
    }

    /// Where the unit `target`, a module or a VHDL entity, is instantiated
    /// in the modules of the project: the module, as a declaration, the
    /// file and the name instantiated there.
    pub(crate) fn instances_of(&self, target: UnitId) -> Vec<(DeclId, FileId, TextRange)> {
        let mut out = Vec::new();
        for unit in self.units() {
            let from = DeclId { unit, index: 0 };
            for (index, instance) in self.instances(unit) {
                let names = self
                    .resolve(&instance.module)
                    .is_some_and(|(u, _)| u == target);
                if let Some(file) = self.file(index).filter(|_| names) {
                    out.push((from, file, instance.module_range));
                }
            }
        }
        // A file in two libraries has its modules twice.
        out.sort_by_key(|(from, file, range)| (*file, range.start(), *from));
        out.dedup_by_key(|(_, file, range)| (*file, *range));
        out
    }
}

use vfl_syntax::TextRange;
