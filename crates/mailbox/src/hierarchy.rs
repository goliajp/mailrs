//! Changes to a user's mailbox catalog when a folder is renamed.

/// Return each mailbox ID and its new name. The source can be an implicit
/// parent. Validate the whole change before the first row is touched.
pub fn rename<K: Clone>(
    rows: &[(K, String)],
    from: &str,
    to: &str,
) -> Result<Vec<(K, String)>, &'static str> {
    if to
        .split('/')
        .any(|part| part.is_empty() || part.trim() != part || part.starts_with('.'))
        || to.contains('\\')
        || to.chars().any(char::is_control)
    {
        return Err("invalid destination mailbox name");
    }
    let mut changes = Vec::new();
    for (id, name) in rows {
        if let Some(tail) = suffix(name, from) {
            changes.push((id.clone(), format!("{to}{tail}")));
        }
    }
    if changes.is_empty() {
        return Ok(changes);
    }
    if !from.eq_ignore_ascii_case(to) {
        if suffix(to, from).is_some() {
            return Err("cannot move a mailbox into its own subtree");
        }
        if rows.iter().any(|(_, name)| suffix(name, to).is_some()) {
            return Err("mailbox destination already exists");
        }
    }
    if changes.iter().any(|(_, name)| name.len() > 254) {
        return Err("renamed mailbox path is too long");
    }
    // Older SQL catalogs can contain physical names differing only by case.
    // Never merge those rows into a single IMAP-visible name on rename.
    let mut names = std::collections::HashSet::new();
    if changes
        .iter()
        .any(|(_, name)| !names.insert(name.to_ascii_lowercase()))
    {
        return Err("ambiguous mailbox hierarchy");
    }
    Ok(changes)
}

fn suffix<'a>(name: &'a str, parent: &str) -> Option<&'a str> {
    let prefix = name.get(..parent.len())?;
    let rest = &name[parent.len()..];
    (prefix.eq_ignore_ascii_case(parent) && (rest.is_empty() || rest.starts_with('/')))
        .then_some(rest)
}
