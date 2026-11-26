use std::collections::{BTreeMap, BTreeSet};
use std::str::FromStr;

use radicle::node;
use radicle::node::{Alias, AliasStore, NodeId};

use crate::cobs::{AliasSuggestion, NamedKey};
use crate::config::Config;
use crate::error::Error;

const ALIAS_SEARCH_LIMIT: usize = 50;

pub mod actor;
pub mod artifact_node;
pub mod board;
pub mod cobs;
pub mod identity;
pub mod inbox;
pub mod issue;
pub mod job;
pub mod patch;
pub mod release;
pub mod release_mut;
pub mod repo;
pub mod thread;

pub trait Profile {
    fn profile(&self) -> radicle::Profile;

    fn config(&self) -> Config {
        let p = self.profile();

        Config {
            public_key: p.public_key,
            alias: p.config.node.alias.clone(),
            seeding_policy: p.config.node.seeding_policy,
            public_explorer: p.config.public_explorer.clone(),
            preferred_seeds: p.config.preferred_seeds.clone(),
        }
    }

    fn check_cobs_cache(&self) -> Result<(), Error> {
        let p = self.profile();
        let cache = radicle::cob::cache::Store::open(
            p.home().cobs().join(radicle::cob::cache::COBS_DB_FILE),
        )?;
        cache.check_version()?;

        Ok(())
    }

    fn node_running(&self) -> bool {
        let p = self.profile();

        radicle::node::Handle::is_running(&radicle::Node::new(p.home().socket_from_env()))
    }

    fn alias(&self, nid: NodeId) -> Option<radicle::node::Alias> {
        let p = self.profile();
        let aliases = p.aliases();

        aliases.alias(&nid)
    }

    fn search_aliases(&self, query: Option<String>) -> Vec<AliasSuggestion> {
        self.search_people(query, Vec::new())
    }

    /// The people `query` finds, best match first, at most
    /// `ALIAS_SEARCH_LIMIT` of them: the followed nodes, the local node and
    /// the nodes known under exactly that alias, where the alias matches, and
    /// the keys of `named` where the name given with each matches. A person
    /// takes the better of the two matches. Blocked nodes are left out of
    /// both. Equal matches are ordered ignoring case: by the name given with
    /// the key if that name matches, by the alias if not. Reads the follow
    /// policies, the two alias stores for the query, and the alias stores once
    /// per key of `named` not found by its alias.
    fn search_people(&self, query: Option<String>, named: Vec<NamedKey>) -> Vec<AliasSuggestion> {
        let p = self.profile();
        let query = query.unwrap_or_default();
        let query = query.trim();
        let policies = p.policies().ok();

        let mut candidates: BTreeMap<NodeId, Option<Alias>> = BTreeMap::new();
        let mut followed = BTreeSet::new();
        // The `following` table holds blocked nodes alongside followed ones, so
        // they have to be filtered out of every source, not just this one.
        let mut blocked = BTreeSet::new();
        if let Some(policies) = policies.as_ref()
            && let Ok(follow_policies) = policies.follow_policies()
        {
            for policy in follow_policies.flatten() {
                match policy.policy {
                    node::policy::Policy::Allow => {
                        followed.insert(policy.nid);
                        candidates.insert(policy.nid, policy.alias);
                    }
                    node::policy::Policy::Block => {
                        blocked.insert(policy.nid);
                    }
                }
            }
        }

        candidates.insert(p.public_key, Some(p.config.node.alias.clone()));

        // `Aliases::reverse_lookup` merges its two stores with `BTreeMap::extend`,
        // which drops node ids when both stores hold the same alias. Query the
        // stores separately so every matching node id survives.
        if let Ok(alias) = Alias::from_str(query) {
            if let Some(policies) = policies.as_ref() {
                extend_candidates(&mut candidates, policies.reverse_lookup(&alias));
            }
            if let Ok(db) = p.database() {
                extend_candidates(&mut candidates, db.reverse_lookup(&alias));
            }
        }

        let needle = query.to_lowercase();
        let aliases = p.aliases();
        let mut names = BTreeMap::new();
        // Only a key whose name matches is added, so that a name never
        // brings in a key by an alias the search above did not find it by.
        for NamedKey { did, name } in named {
            if rank_name(&name, query, false).is_none() {
                continue;
            }
            let nid = *did.as_key();
            candidates.entry(nid).or_insert_with(|| aliases.alias(&nid));
            names.insert(nid, name);
        }

        let mut matches = candidates
            .into_iter()
            .filter(|(nid, _)| !blocked.contains(nid))
            .filter_map(|(nid, alias)| {
                let followed = followed.contains(&nid);
                let by_alias = rank_alias(alias.as_ref(), &needle, followed);
                let by_name = names
                    .get(&nid)
                    .and_then(|name| rank_name(name, query, followed));
                let rank = by_alias.into_iter().chain(by_name).min()?;
                // What equal matches are ordered by: the name if it matches,
                // the alias if not, in lowercase.
                let label = names
                    .get(&nid)
                    .map(|name| name.to_lowercase())
                    .or_else(|| alias.as_ref().map(|alias| alias.to_string().to_lowercase()));

                Some((rank, label, alias, nid))
            })
            .collect::<Vec<_>>();

        matches.sort_by(
            |(a_rank, a_label, a_alias, a_nid), (b_rank, b_label, b_alias, b_nid)| {
                a_rank
                    .cmp(b_rank)
                    .then_with(|| a_label.cmp(b_label))
                    .then_with(|| a_alias.cmp(b_alias))
                    .then_with(|| a_nid.cmp(b_nid))
            },
        );
        matches.truncate(ALIAS_SEARCH_LIMIT);

        matches
            .into_iter()
            .map(|(_, _, alias, nid)| AliasSuggestion {
                did: nid.into(),
                alias,
                followed: followed.contains(&nid),
                is_self: nid == p.public_key,
            })
            .collect()
    }
}

fn extend_candidates(
    candidates: &mut BTreeMap<NodeId, Option<Alias>>,
    found: BTreeMap<Alias, BTreeSet<NodeId>>,
) {
    for (alias, nids) in found {
        for nid in nids {
            candidates.insert(nid, Some(alias.clone()));
        }
    }
}

fn rank_alias(alias: Option<&Alias>, needle: &str, followed: bool) -> Option<u8> {
    let position = match alias {
        None if needle.is_empty() => 3,
        None => return None,
        Some(alias) => {
            let alias = alias.to_string().to_lowercase();

            if alias == needle {
                0
            } else if alias.starts_with(needle) {
                1
            } else if alias.contains(needle) {
                2
            } else {
                return None;
            }
        }
    };

    Some(position * 2 + u8::from(!followed))
}

/// Ranks how well `needle` matches the display name `name`. Lower is better.
///
/// Both are split into words and compared ignoring case. For "Eve Adams":
///
/// 1. `eve adams`: the words are the same.
/// 2. `eve a`: every word of `needle` starts a word of `name`.
/// 3. `dam`: every word of `needle` is inside a word of `name`.
///
/// Within each rank, a followed key comes first. Returns `None` if `needle`
/// has no words or does not match.
fn rank_name(name: &str, needle: &str, followed: bool) -> Option<u8> {
    let name = words(name);
    let needle = words(needle);
    if needle.is_empty() {
        return None;
    }

    let every = |holds: fn(&str, &str) -> bool| {
        needle
            .iter()
            .all(|part| name.iter().any(|word| holds(word, part)))
    };
    let position = if name == needle {
        0
    } else if every(|word, part| word.starts_with(part)) {
        1
    } else if every(|word, part| word.contains(part)) {
        2
    } else {
        return None;
    };

    Some(position * 2 + u8::from(!followed))
}

/// Splits `text` into lowercase words. Any character that is not a letter or
/// a digit separates words, so "Mary-Jane" is two words.
fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod test {
    use std::str::FromStr;

    use radicle::crypto::{Seed, Signer, SigningKey};
    use radicle::node::{Alias, NodeId, config};

    use crate::cobs::NamedKey;
    use crate::config::Config;
    use crate::{AppState, Profile, test};

    use super::{rank_alias, rank_name};

    #[test]
    fn config() {
        let tmp = tempfile::tempdir().unwrap();
        let profile = test::profile(tmp.path(), [0xff; 32]);
        let signer = SigningKey::from_seed(Seed::new([0xff; 32]));
        let state = AppState { profile };

        assert_eq!(
            Profile::config(&state),
            Config {
                public_key: *signer.public_key(),
                alias: Alias::from_str("seed").unwrap(),
                seeding_policy: config::DefaultSeedingPolicy::Block,
                public_explorer: state.profile.config.public_explorer.clone(),
                preferred_seeds: state.profile.config.preferred_seeds.clone(),
            }
        )
    }

    fn node(seed: u8) -> radicle::node::NodeId {
        *SigningKey::from_seed(Seed::new([seed; 32])).public_key()
    }

    #[test]
    fn search_aliases() {
        let tmp = tempfile::tempdir().unwrap();
        let profile = test::profile(tmp.path(), [0xff; 32]);
        let mut policies = profile.policies_mut().unwrap();
        let alice = Alias::from_str("alice").unwrap();
        policies.follow(&node(1), Some(&alice)).unwrap();
        policies
            .follow(&node(2), Some(&Alias::from_str("alicia").unwrap()))
            .unwrap();
        policies.follow(&node(3), Some(&alice)).unwrap();
        policies
            .set_follow_policy(&node(3), radicle::node::policy::Policy::Block)
            .unwrap();
        drop(policies);
        let state = AppState { profile };
        let search = |query: &str| {
            Profile::search_aliases(&state, Some(query.to_string()))
                .into_iter()
                .map(|suggestion| suggestion.did.as_key().to_owned())
                .collect::<Vec<_>>()
        };

        assert_eq!(search("alice"), vec![node(1)]);
        assert_eq!(search("ali"), vec![node(1), node(2)]);
        assert_eq!(search(""), vec![node(1), node(2), state.profile.public_key]);
    }

    #[test]
    fn search_people() {
        let tmp = tempfile::tempdir().unwrap();
        let profile = test::profile(tmp.path(), [0xff; 32]);
        let mut policies = profile.policies_mut().unwrap();
        policies
            .follow(&node(1), Some(&Alias::from_str("alice").unwrap()))
            .unwrap();
        policies
            .follow(&node(2), Some(&Alias::from_str("laptop").unwrap()))
            .unwrap();
        policies
            .follow(&node(3), Some(&Alias::from_str("desk").unwrap()))
            .unwrap();
        policies
            .set_follow_policy(&node(3), radicle::node::policy::Policy::Block)
            .unwrap();
        policies
            .follow(&node(5), Some(&Alias::from_str("Zed").unwrap()))
            .unwrap();
        drop(policies);
        let state = AppState { profile };
        let named = |names: &[(u8, &str)]| {
            names
                .iter()
                .map(|(seed, name)| NamedKey {
                    did: node(*seed).into(),
                    name: (*name).to_owned(),
                })
                .collect::<Vec<_>>()
        };
        let search = |query: &str, names: &[(u8, &str)]| {
            Profile::search_people(&state, Some(query.to_string()), named(names))
                .into_iter()
                .map(|suggestion| *suggestion.did.as_key())
                .collect::<Vec<_>>()
        };

        // Without names it is the search by alias.
        assert_eq!(search("ali", &[]), vec![node(1)]);
        // A name finds a key its alias does not, followed or unknown.
        assert_eq!(
            search("adams", &[(2, "Eve Adams"), (4, "Eve Adams")]),
            vec![node(2), node(4)]
        );
        // The start of any word of a name counts as its start, so it comes
        // before a followed key that only holds the text.
        assert_eq!(
            search("adams", &[(2, "Les Madams"), (4, "Eve Adams")]),
            vec![node(4), node(2)]
        );
        // A name match takes its place among the alias matches: the whole
        // name before the start of an alias.
        assert_eq!(search("ali", &[(4, "Ali")]), vec![node(4), node(1)]);
        // A key takes the better of its alias and its name: the followed key
        // named the same comes first, though its alias only starts with it.
        assert_eq!(
            search("ali", &[(1, "Ali"), (4, "Ali")]),
            vec![node(1), node(4)]
        );
        // Each word of the query is matched separately.
        assert_eq!(
            search("eve a", &[(2, "Steve Abbot"), (4, "Eve Adams")]),
            vec![node(4), node(2)]
        );
        // A hyphen separates words like a space does. Repeated and
        // non-breaking spaces count as one space.
        assert_eq!(
            search("jane", &[(2, "Les Majanes"), (4, "Mary-Jane  Watson")]),
            vec![node(4), node(2)]
        );
        assert_eq!(
            search("mary jane w", &[(4, "Mary-Jane\u{a0}Watson")]),
            vec![node(4)]
        );
        // Equal matches are ordered by name, ignoring case, not by alias.
        assert_eq!(
            search("eve", &[(1, "Eve Zimmer"), (2, "eve adams")]),
            vec![node(2), node(1)]
        );
        // An alias is ordered among the names, ignoring its case too.
        assert_eq!(search("ze", &[(1, "Zea Park")]), vec![node(1), node(5)]);
        // Two keys with the same name are ordered by alias.
        assert_eq!(
            search("eve", &[(1, "Eve Adams"), (2, "Eve Adams")]),
            vec![node(1), node(2)]
        );
        // With nothing typed a name adds nobody.
        assert_eq!(search("", &[(4, "Eve Adams")]), search("", &[]));
        // A name that does not match finds nobody.
        assert_eq!(search("adams", &[(4, "Eve")]), Vec::<NodeId>::new());
        // A blocked key is left out, whatever its name.
        assert_eq!(search("adams", &[(3, "Eve Adams")]), Vec::<NodeId>::new());
    }

    #[test]
    fn rank_alias_orders_matches() {
        let alias = |name: &str| Alias::from_str(name).unwrap();
        let rank = |name: &str, needle: &str, followed: bool| {
            rank_alias(Some(&alias(name)), needle, followed)
        };

        assert!(rank("alice", "alice", false) < rank("alice", "ali", false));
        assert!(rank("alice", "ali", false) < rank("malice", "ali", false));
        assert!(rank("alice", "ali", true) < rank("alice", "ali", false));
        assert_eq!(rank("bob", "ali", true), None);
        assert_eq!(rank_alias(None, "ali", true), None);
        assert!(rank_alias(None, "", true).is_some());
    }
    #[test]
    fn rank_name_orders_matches() {
        let rank = |name: &str, needle: &str| rank_name(name, needle, false);

        // Same words, then word starts, then parts of words.
        assert!(rank("Eve Adams", "eve adams") < rank("Eve Adams", "eve a"));
        assert!(rank("Eve Adams", "eve a") < rank("Steve Abbot", "eve a"));
        assert_eq!(rank("Eve Adams", "bob"), None);
        assert_eq!(rank("Eve Adams", "eve bob"), None);
        assert!(rank_name("Eve Adams", "eve", true) < rank("Eve Adams", "eve"));

        // Case is ignored.
        assert_eq!(
            rank("Eve Adams", "EVE ADAMS"),
            rank("eve adams", "eve adams")
        );

        // Hyphens, apostrophes and repeated or non-breaking spaces all
        // separate words.
        assert_eq!(rank("Mary-Jane", "jane"), rank("Mary Jane", "jane"));
        assert_eq!(rank("O'Brien", "brien"), rank("O Brien", "brien"));
        assert_eq!(
            rank("Eve  Adams", "eve adams"),
            rank("Eve Adams", "eve adams")
        );
        assert_eq!(
            rank("Eve\u{a0}Adams", "eve adams"),
            rank("Eve Adams", "eve adams")
        );
        assert_eq!(
            rank("Mary-Jane", "mary jane"),
            rank("Mary Jane", "mary jane")
        );

        // The query can start at any word of the name.
        assert_eq!(
            rank("Mary Jane Watson", "jane w"),
            rank("Jane Watson", "jane w")
        );

        // A query with no letter or digit matches nothing.
        assert_eq!(rank("Eve Adams", ""), None);
        assert_eq!(rank("Mary-Jane", "-"), None);
    }
}
