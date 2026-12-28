use std::cell::OnceCell;

use crate::flatbuffers::containers::hash_map::HashMapView;
use crate::flatbuffers::unsafe_tools::{VerifiedFlatbufferMemory, fb_vector_to_slice};
use crate::request::Request;
use crate::utils::{Hash, ShortHash, fast_hash};

#[cfg(feature = "single-thread")]
pub(crate) type FilterDataContextRef = std::rc::Rc<FilterDataContext>;
#[cfg(not(feature = "single-thread"))]
pub(crate) type FilterDataContextRef = std::sync::Arc<FilterDataContext>;

// The struct is used to store the flatbuffer and supporting data
// for both network filter and cosmetic filters.
// Supposed to be stored via FilterDataContextRef to avoid copying the data.
pub(crate) struct FilterDataContext {
    pub(crate) memory: VerifiedFlatbufferMemory,
    pub(crate) debug: bool,
    /// Per network rule list: jump tables of its token, `$domain=` and `$to=` maps.
    pub(crate) token_indexes: Vec<[TokenIndex; 3]>,
}

/// Raijin: where the keys of a sorted token map with the same leading bits begin. The keys are hashes, so a few
/// remain to be searched after one step, instead of the whole map (17 steps, most of them cache misses).
pub(crate) struct TokenIndex {
    shift: u32,
    starts: Box<[u32]>,
}

impl TokenIndex {
    fn new(keys: &[ShortHash]) -> Self {
        // About four keys per entry; a small map is searched whole.
        let bits = (keys.len() / 4).max(1).ilog2().min(16);
        if bits < 4 {
            return Self {
                shift: 0,
                starts: Box::default(),
            };
        }
        let shift = u32::BITS - bits;
        let mut starts = vec![0u32; (1 << bits) + 1].into_boxed_slice();
        for key in keys {
            starts[(key >> shift) as usize + 1] += 1;
        }
        for i in 1..starts.len() {
            starts[i] += starts[i - 1];
        }
        Self { shift, starts }
    }

    /// The part of the `len` keys that `key` can be in.
    #[inline]
    pub(crate) fn range(&self, key: ShortHash, len: usize) -> std::ops::Range<usize> {
        if self.starts.is_empty() {
            return 0..len;
        }
        let at = (key >> self.shift) as usize;
        self.starts[at] as usize..self.starts[at + 1] as usize
    }
}

impl FilterDataContext {
    pub(crate) fn new(memory: VerifiedFlatbufferMemory) -> FilterDataContextRef {
        let root = memory.root();
        let debug = root.debug();
        let token_indexes = root
            .network_rules()
            .iter()
            .map(|list| {
                [
                    TokenIndex::new(fb_vector_to_slice(list.filter_map_index())),
                    TokenIndex::new(fb_vector_to_slice(list.opt_domains_map_index())),
                    TokenIndex::new(fb_vector_to_slice(list.opt_to_domains_map_index())),
                ]
            })
            .collect();
        FilterDataContextRef::new(Self {
            token_indexes,
            memory,
            debug,
        })
    }

    /// Those of the names given by `names` that are among the engine's `$domain=` and `$to=` domains.
    fn resolve_sites(&self, names: impl FnOnce(&mut dyn FnMut(&str))) -> Sites {
        let root = self.memory.root();
        let domains = HashMapView::<&str, DomainId, _, _>::new(
            root.unique_domains_index(),
            root.unique_domains_values(),
        );
        let mut sites = Sites::default();
        names(&mut |name| {
            if let Some(id) = domains.get(name) {
                sites.ids.push(id);
                sites.hashes.push(fast_hash(name));
            }
        });
        sites
    }
}

/// Index of a domain among the engine's unique `$domain=` and `$to=` domains.
pub(crate) type DomainId = u32;

/// Raijin: the names of a host that some rule limits itself to. Most hosts have none, so most lists and most
/// site-limited rules need no lookup.
#[derive(Default)]
struct Sites {
    ids: Vec<DomainId>,
    hashes: Vec<Hash>,
}

/// A [`Request`] being checked by one engine. The context resolves and caches the source and
/// destination domains separately, the first time a filter list needs each set.
pub(crate) struct RequestContext<'a> {
    pub(crate) request: &'a Request,
    filter_data_context: &'a FilterDataContext,
    source: OnceCell<Sites>,
    destination: OnceCell<Sites>,
}

impl<'a> RequestContext<'a> {
    pub(crate) fn new(filter_data_context: &'a FilterDataContext, request: &'a Request) -> Self {
        Self {
            request,
            filter_data_context,
            source: OnceCell::new(),
            destination: OnceCell::new(),
        }
    }

    #[inline]
    fn source(&self) -> &Sites {
        self.source.get_or_init(|| {
            self.filter_data_context
                .resolve_sites(|found| self.request.source_names(found))
        })
    }

    #[inline]
    fn destination(&self) -> &Sites {
        self.destination.get_or_init(|| {
            self.filter_data_context
                .resolve_sites(|found| self.request.destination_names(found))
        })
    }

    /// `None` if the request has no source hostname.
    #[inline]
    pub(crate) fn source_domain_ids(&self) -> Option<&[DomainId]> {
        (!self.request.source_hostname.is_empty()).then(|| self.source().ids.as_slice())
    }

    /// `None` if the request has no hostname.
    #[inline]
    pub(crate) fn destination_domain_ids(&self) -> Option<&[DomainId]> {
        (!self.request.hostname.is_empty()).then(|| self.destination().ids.as_slice())
    }

    /// Raijin: keys of the source in the `$domain=` token maps.
    #[inline]
    pub(crate) fn source_domain_hashes(&self) -> &[Hash] {
        &self.source().hashes
    }

    /// Raijin: keys of the destination in the `$to=` token maps.
    #[inline]
    pub(crate) fn destination_domain_hashes(&self) -> &[Hash] {
        &self.destination().hashes
    }
}
