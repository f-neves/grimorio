//! O que as linhas do deck e as da coleção têm em comum no banco. `table` é o
//! nome da tabela, sempre escrito no código.

use std::collections::BTreeSet;

use grimorio_core::decks::Printing;
use grimorio_core::import::ImportLine;
use grimorio_core::storage::StoreError;
use grimorio_core::tags::TagEdit;
use rusqlite::{Connection, params};
use serde_json::Value;

use crate::{Outcome, failed};

/// Agora, em milissegundos desde 1970.
pub(crate) const NOW: &str = "CAST(unixepoch('subsec') * 1000 AS INTEGER)";

/// Um uuid versão 4.
pub(crate) const UUID: &str = "(SELECT lower(substr(h, 1, 8) || '-' || substr(h, 9, 4) || '-4' ||
    substr(h, 14, 3) || '-' || substr('89AB', 1 + (random() & 3), 1) || substr(h, 18, 3) ||
    '-' || substr(h, 21)) FROM (SELECT hex(randomblob(16)) AS h))";

/// Sem os dois ids, cartas diferentes passariam por uma só.
pub(crate) fn check_printing(printing: &Printing) -> Outcome<()> {
    if filled(&printing.id).is_none() || filled(&printing.oracle_id).is_none() {
        return Err(StoreError::Invalid(
            "impressão sem id ou sem oracle_id".into(),
        ));
    }
    Ok(())
}

/// Soma sem passar do que cabe em 32 bits.
pub(crate) fn add_quantity(conn: &Connection, table: &str, id: &str, quantity: u32) -> Outcome<()> {
    conn.prepare_cached(&format!(
        "UPDATE {table} SET quantity = MIN(quantity + ?2, 4294967295) WHERE id = ?1"
    ))
    .and_then(|mut update| update.execute(params![id, quantity]))
    .map_err(failed)?;
    Ok(())
}

/// Na importação, a soma que não cabe é erro: ninguém veria as cópias que faltam.
pub(crate) fn check_sum(
    conn: &Connection,
    table: &str,
    id: &str,
    line: &ImportLine,
) -> Outcome<()> {
    let fits: bool = conn
        .prepare_cached(&format!(
            "SELECT quantity + ?2 <= 4294967295 FROM {table} WHERE id = ?1"
        ))
        .and_then(|mut select| select.query_row(params![id, line.quantity], |row| row.get(0)))
        .map_err(failed)?;
    if fits {
        return Ok(());
    }
    Err(too_many(&line.name))
}

pub(crate) fn too_many(name: &str) -> StoreError {
    let reason = format!("a soma das cópias de {name} passa de 4.294.967.295");
    StoreError::Invalid(reason.into())
}

pub(crate) fn remove(conn: &Connection, table: &str, id: &str) -> Outcome<()> {
    conn.prepare_cached(&format!(
        "UPDATE {table} SET deleted_at = {NOW} WHERE id = ?1"
    ))
    .and_then(|mut update| update.execute([id]))
    .map_err(failed)?;
    Ok(())
}

/// Põe e tira etiquetas de uma linha. Diz se ela mudou.
pub(crate) fn edit_tags(conn: &Connection, table: &str, id: &str, edit: &TagEdit) -> Outcome<bool> {
    let before = read_tags(conn, table, id)?;
    let mut tags = before.clone().unwrap_or_default();
    tags.retain(|tag| !edit.take.iter().any(|key| *tag == *key.0));
    for key in &edit.put {
        if !tags.iter().any(|tag| *tag == *key.0) {
            tags.push(Value::from(&*key.0));
        }
    }
    if before.unwrap_or_default() == tags {
        return Ok(false);
    }
    write_tags(conn, table, id, Some(tags))?;
    Ok(true)
}

fn write_tags(conn: &Connection, table: &str, id: &str, tags: Option<Vec<Value>>) -> Outcome<()> {
    let text = tags.map(|tags| Value::from(tags).to_string());
    conn.prepare_cached(&format!("UPDATE {table} SET tags = ?2 WHERE id = ?1"))
        .and_then(|mut update| update.execute(params![id, text]))
        .map_err(failed)?;
    Ok(())
}

/// Junta em `to` as etiquetas postas à mão em `from`. Diz se `to` mudou. Sem
/// etiqueta nenhuma, vale a automática (`NULL`) se um dos lados a tinha.
pub(crate) fn merge_tags(conn: &Connection, table: &str, from: &str, to: &str) -> Outcome<bool> {
    let extra = read_tags(conn, table, from)?;
    add_tags(conn, table, to, extra)
}

/// Dá a `to`, que acabou de nascer de `from`, as etiquetas dela. Nenhuma, por escolha da pessoa, não é
/// o mesmo que a automática.
pub(crate) fn copy_tags(conn: &Connection, table: &str, from: &str, to: &str) -> Outcome<()> {
    let tags = read_tags(conn, table, from)?;
    write_tags(conn, table, to, tags)
}

/// Junta `extra` às etiquetas de `to`, com a regra de [`merge_tags`].
pub(crate) fn add_tags(
    conn: &Connection,
    table: &str,
    to: &str,
    extra: Option<Vec<Value>>,
) -> Outcome<bool> {
    let before = read_tags(conn, table, to)?;
    let automatic = extra.is_none() || before.is_none();
    let mut tags = before.clone().unwrap_or_default();
    for tag in extra.unwrap_or_default() {
        if !tags.contains(&tag) {
            tags.push(tag);
        }
    }
    let after = Some(tags).filter(|tags| !(automatic && tags.is_empty()));
    if before == after {
        return Ok(false);
    }
    write_tags(conn, table, to, after)?;
    Ok(true)
}

fn read_tags(conn: &Connection, table: &str, id: &str) -> Outcome<Option<Vec<Value>>> {
    let text: Option<String> = conn
        .prepare_cached(&format!("SELECT tags FROM {table} WHERE id = ?1"))
        .and_then(|mut select| select.query_row([id], |row| row.get(0)))
        .map_err(failed)?;
    text.map(|text| serde_json::from_str(&text))
        .transpose()
        .map_err(|error| StoreError::Failed(error.to_string()))
}

/// Põe na linha que acabou de entrar a data e as etiquetas que ela tinha no backup. Se ela
/// se somou a outra, fica a data mais antiga e as etiquetas se juntam.
pub(crate) fn keep_history(
    conn: &Connection,
    table: &str,
    id: &str,
    is_new: bool,
    line: &ImportLine,
) -> Outcome<()> {
    if let Some(added_at) = line.added_at {
        conn.prepare_cached(&format!(
            "UPDATE {table} SET added_at = ?2 WHERE id = ?1 AND added_at > ?2"
        ))
        .and_then(|mut update| update.execute(params![id, added_at]))
        .map_err(failed)?;
    }
    let Some(tags) = &line.tags else {
        return Ok(());
    };
    let mut unique = Vec::new();
    for tag in tags {
        let tag = Value::from(tag.as_str());
        if !unique.contains(&tag) {
            unique.push(tag);
        }
    }
    if is_new {
        // Vazia também vale: o usuário tirou todas.
        return write_tags(conn, table, id, Some(unique));
    }
    add_tags(conn, table, id, Some(unique)).map(|_| ())
}

/// Anota em `from`, que já saiu, a linha a que ela se juntou.
pub(crate) fn point_to(conn: &Connection, table: &str, from: &str, to: &str) -> Outcome<()> {
    conn.prepare_cached(&format!(
        "UPDATE {table} SET merged_into = ?2 WHERE id = ?1"
    ))
    .and_then(|mut update| update.execute([from, to]))
    .map_err(failed)?;
    Ok(())
}

/// O texto sem espaços nas pontas, se sobrar algum.
pub(crate) fn filled(text: &str) -> Option<&str> {
    Some(text.trim()).filter(|text| !text.is_empty())
}

/// Cada id uma vez, na ordem em que veio.
pub(crate) fn unique<T: Ord>(ids: &[T]) -> impl Iterator<Item = &T> {
    let mut seen = BTreeSet::new();
    ids.iter().filter(move |id| seen.insert(*id))
}

/// Põe `ids` no começo, nesta ordem, e o resto depois, na ordem em que estava.
pub(crate) fn reorder(conn: &Connection, table: &str, ids: &[&str]) -> Outcome<()> {
    let mut rest: Vec<(String, i64)> = conn
        .prepare_cached(&format!(
            "SELECT id, sort_order FROM {table} WHERE deleted_at IS NULL
             ORDER BY sort_order, created_at DESC, id"
        ))
        .and_then(|mut select| {
            let rows = select.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
            rows.collect()
        })
        .map_err(failed)?;
    let mut ordered = Vec::with_capacity(rest.len());
    for wanted in unique(ids) {
        let at = rest.iter().position(|(id, _)| id == wanted);
        ordered.push(rest.remove(at.ok_or(StoreError::NotFound)?));
    }
    ordered.append(&mut rest);
    for (position, (id, current)) in (0..).zip(ordered) {
        // Só o que mudou de lugar vira gravação, e depois subida.
        if position != current {
            conn.prepare_cached(&format!("UPDATE {table} SET sort_order = ?2 WHERE id = ?1"))
                .and_then(|mut update| update.execute(params![id, position]))
                .map_err(failed)?;
        }
    }
    Ok(())
}
