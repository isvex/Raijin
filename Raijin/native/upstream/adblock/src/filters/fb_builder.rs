//! Builder for creating flatbuffer with serialized engine.

use std::collections::HashMap;
use std::hash::BuildHasherDefault;

use flatbuffers::WIPOffset;
use rustc_hash::FxHasher;

use crate::flatbuffers::containers::flat_serialize::FlatBuilder;
use crate::flatbuffers::containers::hash_map::HashMapBuilder;
use crate::flatbuffers::unsafe_tools::VerifiedFlatbufferMemory;
use crate::utils::{Hash, fast_hash};

use super::filter_data_context::DomainId;
use super::flat::fb;

#[derive(Default)]
pub(crate) struct EngineFlatBuilder<'a> {
    fb_builder: flatbuffers::FlatBufferBuilder<'a>,
    /// Maps domain names to domain IDs.
    unique_domains: HashMapBuilder<String, DomainId>,
    next_domain_id: DomainId,
    /// Raijin: where each distinct string was written, by its hash (see `create_string`).
    strings: HashMap<Hash, WIPOffset<&'a str>, BuildHasherDefault<FxHasher>>,
}

impl<'a> EngineFlatBuilder<'a> {
    pub fn get_or_insert_unique_domain(&mut self, name: &str) -> DomainId {
        // An empty key marks an empty slot; no lookup returns `DomainId::MAX`.
        if name.is_empty() {
            return DomainId::MAX;
        }
        let next_id = self.next_domain_id;
        let id = *self.unique_domains.get_or_insert(name.to_owned(), next_id);
        self.next_domain_id = next_id.max(id + 1);
        id
    }

    pub fn finish(
        mut self,
        network_rules: flatbuffers::WIPOffset<
            flatbuffers::Vector<'a, flatbuffers::ForwardsUOffset<fb::NetworkFilterList<'a>>>,
        >,
        cosmetic_rules: WIPOffset<fb::CosmeticFilters<'_>>,
        source_info_vec: WIPOffset<
            flatbuffers::Vector<'a, flatbuffers::ForwardsUOffset<fb::SourceInfo<'a>>>,
        >,
        debug: bool,
    ) -> VerifiedFlatbufferMemory {
        let unique_domains = std::mem::take(&mut self.unique_domains);
        let unique_domains = HashMapBuilder::finish(unique_domains, &mut self);
        let engine = fb::Engine::create(
            self.raw_builder(),
            &fb::EngineArgs {
                network_rules: Some(network_rules),
                unique_domains_index: Some(unique_domains.keys),
                unique_domains_values: Some(unique_domains.values),
                cosmetic_filters: Some(cosmetic_rules),
                debug,
                source_info: Some(source_info_vec),
            },
        );
        self.raw_builder().finish(engine, None);
        VerifiedFlatbufferMemory::from_builder(self.into_raw_builder())
    }
}

impl<'a> FlatBuilder<'a> for EngineFlatBuilder<'a> {
    /// Raijin: a string that was already written is used again. The lists repeat most site names (in 0.14 the
    /// rules keep the names themselves, not their hashes).
    fn create_string(&mut self, s: &str) -> WIPOffset<&'a str> {
        let hash = fast_hash(s);
        if let Some(&written) = self.strings.get(&hash) {
            let data = self.fb_builder.unfinished_data();
            let at = data.len() - written.value() as usize;
            if data[at..].starts_with(&(s.len() as u32).to_le_bytes())
                && data[at + 4..].starts_with(s.as_bytes())
            {
                return written;
            }
        }
        let offset = self.fb_builder.create_string(s);
        self.strings.insert(hash, offset);
        offset
    }

    fn raw_builder(&mut self) -> &mut flatbuffers::FlatBufferBuilder<'a> {
        &mut self.fb_builder
    }

    fn into_raw_builder(self) -> flatbuffers::FlatBufferBuilder<'a> {
        self.fb_builder
    }
}
