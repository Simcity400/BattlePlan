mod targets;

use super::{
    COUNTRY, Country, Game, Result, STATE, Snapshot, appearance::CHARACTER,
    equipment::FLAG_MANAGER, read_blocks,
};
use engine_native::{ccharacter, ccountry, cflag_manager, cgame_state, cscript_flag};
use engine_native_memory::cpdx_array::Array;
use replay_data::rows::{
    Recorded, ScriptFlagRow, ScriptVariableNameRow, ScriptVariableValueRow, ScriptVariablesRow,
    TableId, TableRows,
};
use std::collections::BTreeMap;

const GLOBAL_VARIABLES: usize = 0x960;
const STATE_ID: usize = 0x48;
const STATE_FLAGS: usize = 0x520;
const STATE_VARIABLES: usize = 0x7a8;
const CHARACTER_VARIABLES: usize = 0x110;
const CHARACTER_FLAGS: usize = 0x140;
const VARIABLE_HEADER: usize = 0x21;
const FLAG_HEADER: usize = cflag_manager::ROWS + 16;

const GLOBAL_SCOPE: u8 = 0;
const COUNTRY_SCOPE: u8 = 1;
const STATE_SCOPE: u8 = 2;
const CHARACTER_SCOPE: u8 = 3;

struct Scope {
    kind: u8,
    id: u32,
    flags: usize,
    variables: usize,
}

impl Game {
    pub(super) fn scripts(&self, state: usize, countries: &[Country], snapshot: &mut Snapshot) {
        let scopes = self.script_scopes(state, countries);
        let scopes = scopes.as_deref().map_err(|&reason| reason);
        snapshot.record(
            TableId::ScriptFlags,
            scopes.and_then(|roster| self.scoped_flags(roster)),
        );
        snapshot.group(
            [
                TableId::ScriptVariables,
                TableId::ScriptVariableNames,
                TableId::ScriptVariableValues,
            ],
            scopes.and_then(|roster| self.scoped_variables(roster)),
        );
        snapshot.record(
            TableId::GlobalSavedEventTargets,
            self.saved_event_targets(state),
        );
    }

    fn script_scopes(&self, state: usize, countries: &[Country]) -> Result<Vec<Scope>> {
        let mut scopes = vec![Scope {
            kind: GLOBAL_SCOPE,
            id: 0,
            flags: self.pointer(state, cgame_state::GLOBAL_FLAGS)?,
            variables: self.pointer(state, GLOBAL_VARIABLES)?,
        }];
        let pointers: Vec<_> = countries.iter().map(|country| country.pointer).collect();
        read_blocks::<{ ccountry::FLAG_MANAGER + 8 }>(self.pid, &pointers, |index, _, body| {
            let id = countries[index].id;
            if body.pointer(0)? != self.site(COUNTRY)? || body.field::<u32>(ccountry::ID)? != id {
                return Err("native script country identity mismatch");
            }
            scopes.push(Scope {
                kind: COUNTRY_SCOPE,
                id,
                flags: body.pointer(ccountry::FLAG_MANAGER)?,
                variables: body.pointer(ccountry::VARIABLES)?,
            });
            Ok(())
        })?;
        let states = self.slots(state, cgame_state::STATES)?;
        let before = scopes.len();
        read_blocks::<{ STATE_VARIABLES + 8 }>(
            self.pid,
            states.get(1..).unwrap_or_default(),
            |index, _, body| {
                let id = body.field::<u32>(STATE_ID)?;
                if body.pointer(0)? != self.site(STATE)? || id as usize != index + 1 {
                    return Err("native script state identity mismatch");
                }
                scopes.push(Scope {
                    kind: STATE_SCOPE,
                    id,
                    flags: body.pointer(STATE_FLAGS)?,
                    variables: body.pointer(STATE_VARIABLES)?,
                });
                Ok(())
            },
        )?;
        if scopes.len() == before {
            return Err("native script states missing");
        }
        let manager = self.character_manager(state)?;
        for offset in [
            ccharacter::manager::HISTORICAL_CHARACTERS,
            ccharacter::manager::DYNAMIC_CHARACTERS,
        ] {
            let characters = self.slots(manager, offset)?;
            read_blocks::<16>(self.pid, &characters, |_, pointer, body| {
                if body.pointer(0)? != self.site(CHARACTER)?
                    || body.field::<u32>(ccharacter::TYPE)? != ccharacter::REFERENCE_TYPE
                {
                    return Err("native script character identity mismatch");
                }
                scopes.push(Scope {
                    kind: CHARACTER_SCOPE,
                    id: body.field(ccharacter::ID)?,
                    flags: pointer + CHARACTER_FLAGS,
                    variables: pointer + CHARACTER_VARIABLES,
                });
                Ok(())
            })?;
        }
        scopes.sort_unstable_by_key(|scope| (scope.kind, scope.id));
        if scopes
            .windows(2)
            .any(|pair| (pair[0].kind, pair[0].id) == (pair[1].kind, pair[1].id))
        {
            return Err("duplicate native script scope");
        }
        Ok(scopes)
    }

    fn scoped_flags(&self, scopes: &[Scope]) -> Result<TableRows> {
        let pointers: Vec<_> = scopes.iter().map(|scope| scope.flags).collect();
        if pointers.contains(&0) {
            return Err("null native script flag manager");
        }
        let mut rows = Vec::new();
        read_blocks::<FLAG_HEADER>(self.pid, &pointers, |index, pointer, header| {
            if header.pointer(0)? != self.site(FLAG_MANAGER)? {
                return Err("native script flag manager type mismatch");
            }
            let array =
                Array::from_header(header.field(cflag_manager::ROWS)?, cscript_flag::STRIDE)
                    .ok_or("invalid native script flag array")?;
            if array.count != 0 {
                let scope = &scopes[index];
                let flags = self.script_flags(pointer)?;
                if flags.len() != array.count as usize {
                    return Err("native script flags changed during capture");
                }
                rows.extend(flags.into_iter().map(|flag| ScriptFlagRow {
                    scope_kind: scope.kind,
                    scope_id: scope.id,
                    token: flag.token,
                    set_hour: flag.set_hour,
                    value: flag.value,
                    remaining_days: flag.remaining_days,
                }));
            }
            Ok(())
        })?;
        Ok(TableRows::ScriptFlags(rows))
    }

    fn scoped_variables(&self, scopes: &[Scope]) -> Result<[TableRows; 3]> {
        let pointers: Vec<_> = scopes.iter().map(|scope| scope.variables).collect();
        if pointers.contains(&0) {
            return Err("null native script variable store");
        }
        let mut rows = Vec::with_capacity(scopes.len());
        let mut entries = Vec::new();
        read_blocks::<VARIABLE_HEADER>(self.pid, &pointers, |index, _, header| {
            let scope = &scopes[index];
            let store = self.variable_store(&header)?;
            rows.push(ScriptVariablesRow {
                scope_kind: scope.kind,
                scope_id: scope.id,
                entries: Vec::new(),
                seed: Recorded::Value(Some(store.seed)),
            });
            entries.extend(store.entries.into_iter().map(|entry| (scope, entry)));
            Ok(())
        })?;
        let mut ids: BTreeMap<_, _> = entries
            .iter()
            .map(|(_, variable)| (&variable.name, 0_u32))
            .collect();
        let mut names = Vec::with_capacity(ids.len());
        for (name, id) in &mut ids {
            *id = u32::try_from(names.len())
                .map_err(|_| "native script variable name index overflow")?;
            names.push(ScriptVariableNameRow {
                id: *id,
                name: (*name).clone(),
            });
        }
        let mut values = Vec::with_capacity(entries.len());
        for (scope, variable) in &entries {
            values.push(ScriptVariableValueRow {
                scope_kind: scope.kind,
                scope_id: scope.id,
                var_id: ids[&variable.name],
                value_raw: variable.value_raw,
            });
        }
        let key = |row: &ScriptVariableValueRow| (row.scope_kind, row.scope_id, row.var_id);
        values.sort_unstable_by_key(key);
        if values.windows(2).any(|pair| key(&pair[0]) == key(&pair[1])) {
            return Err("duplicate native script variable");
        }
        Ok([
            TableRows::ScriptVariables(rows),
            TableRows::ScriptVariableNames(names),
            TableRows::ScriptVariableValues(values),
        ])
    }
}
