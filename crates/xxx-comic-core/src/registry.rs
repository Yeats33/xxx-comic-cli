use crate::adapter::ComicAdapter;
use crate::bilibili_manga::{BilibiliMangaAdapter, DEFINITION as BILIBILI_DEFINITION};
use crate::copymanga::{CopymangaAdapter, DEFINITION as COPYMANGA_DEFINITION};
use crate::hanimeone::HanimeOneAdapter;
use crate::hitomi::{HitomiAdapter, DEFINITION as HITOMI_DEFINITION};
use crate::jmcomic::JmcomicAdapter;
use crate::manhuagui::{ManhuaguiAdapter, DEFINITION as MANHUAGUI_DEFINITION};
use crate::model::{AdapterCapability, FetchPolicy};
use crate::model_extra::AdapterStatus;
use crate::probe_only::{ProbeOnlyAdapter, SiteDefinition};
use crate::wnacg::{WnacgAdapter, DEFINITION as WNACG_DEFINITION};

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct AdapterDescriptor {
    pub adapter_id: String,
    pub category_id: String,
    pub official_hosts: Vec<String>,
    pub candidate_hosts: Vec<String>,
    pub capabilities: Vec<AdapterCapability>,
    pub default_fetch_policy: FetchPolicy,
    pub status: AdapterStatus,
    pub reason: String,
    pub fixture_url: String,
}

#[derive(Debug, Clone, Copy)]
struct RegistryEntry {
    descriptor: fn() -> AdapterDescriptor,
    adapter: fn() -> Box<dyn ComicAdapter>,
}

fn descriptor_for_site(definition: SiteDefinition) -> AdapterDescriptor {
    AdapterDescriptor {
        adapter_id: definition.id.into(),
        category_id: "adult_manga".into(),
        official_hosts: definition
            .official_hosts
            .iter()
            .map(|value| (*value).into())
            .collect(),
        candidate_hosts: definition
            .candidate_hosts
            .iter()
            .map(|value| (*value).into())
            .collect(),
        capabilities: crate::live::capabilities(),
        default_fetch_policy: FetchPolicy::offline(),
        status: AdapterStatus::Implemented,
        reason: definition.reason.into(),
        fixture_url: definition.fixture_url.into(),
    }
}

fn hanimeone_descriptor() -> AdapterDescriptor {
    AdapterDescriptor {
        adapter_id: "hanimeone".into(),
        category_id: "adult_manga".into(),
        official_hosts: vec!["hanimeone.me".into()],
        candidate_hosts: Vec::new(),
        capabilities: HanimeOneAdapter.capabilities(),
        default_fetch_policy: FetchPolicy::offline(),
        status: AdapterStatus::Implemented,
        reason: "Read-only HTML metadata and visible chapter/image locator probe".into(),
        fixture_url: "https://hanimeone.me/comic/11973".into(),
    }
}

fn jmcomic_descriptor() -> AdapterDescriptor {
    AdapterDescriptor {
        adapter_id: "jmcomic".into(),
        category_id: "adult_manga".into(),
        official_hosts: vec!["18comic.vip".into(), "jmcomic.vip".into()],
        candidate_hosts: vec!["18comic.org".into(), "jmcomic.org".into(), "www.cdnhth.net".into(), "www.cdnbea.net".into()],
        capabilities: JmcomicAdapter::default().capabilities(),
        default_fetch_policy: FetchPolicy::offline(),
        status: AdapterStatus::Implemented,
        reason: "Delegates public metadata and chapter downloads to the formal jmcomic-cli using fixed argv, then emits xxx-comic manifests for verify/export.".into(),
        fixture_url: "https://18comic.vip/album/12345".into(),
    }
}

fn site_descriptor(definition: SiteDefinition) -> AdapterDescriptor {
    descriptor_for_site(definition)
}

const REGISTRY: &[RegistryEntry] = &[
    RegistryEntry {
        descriptor: hanimeone_descriptor,
        adapter: || Box::new(HanimeOneAdapter),
    },
    RegistryEntry {
        descriptor: jmcomic_descriptor,
        adapter: || Box::new(JmcomicAdapter::default()),
    },
    RegistryEntry {
        descriptor: || site_descriptor(BILIBILI_DEFINITION),
        adapter: || Box::new(BilibiliMangaAdapter),
    },
    RegistryEntry {
        descriptor: || site_descriptor(MANHUAGUI_DEFINITION),
        adapter: || Box::new(ManhuaguiAdapter),
    },
    RegistryEntry {
        descriptor: || site_descriptor(WNACG_DEFINITION),
        adapter: || Box::new(WnacgAdapter),
    },
    RegistryEntry {
        descriptor: || site_descriptor(HITOMI_DEFINITION),
        adapter: || Box::new(HitomiAdapter),
    },
    RegistryEntry {
        descriptor: || site_descriptor(COPYMANGA_DEFINITION),
        adapter: || Box::new(CopymangaAdapter),
    },
];

pub fn adapter_descriptors() -> Vec<AdapterDescriptor> {
    REGISTRY.iter().map(|entry| (entry.descriptor)()).collect()
}

pub fn create_adapter(adapter_id: &str) -> Option<Box<dyn ComicAdapter>> {
    REGISTRY
        .iter()
        .find(|entry| (entry.descriptor)().adapter_id == adapter_id)
        .map(|entry| (entry.adapter)())
}

pub fn descriptor(adapter_id: &str) -> Option<AdapterDescriptor> {
    REGISTRY
        .iter()
        .find(|entry| (entry.descriptor)().adapter_id == adapter_id)
        .map(|entry| (entry.descriptor)())
}

pub fn probe_only_adapter(adapter_id: &str) -> Option<ProbeOnlyAdapter> {
    match adapter_id {
        "bilibili-manga" => Some(BilibiliMangaAdapter.adapter()),
        "manhuagui" => Some(ManhuaguiAdapter.adapter()),
        "wnacg" => Some(WnacgAdapter.adapter()),
        "hitomi" => Some(HitomiAdapter.adapter()),
        "copymanga" => Some(CopymangaAdapter.adapter()),
        _ => None,
    }
}

pub fn adapter_for_url(url: &str) -> Option<(AdapterDescriptor, Box<dyn ComicAdapter>)> {
    REGISTRY.iter().find_map(|entry| {
        let adapter = (entry.adapter)();
        if adapter.matches_url(url) {
            Some(((entry.descriptor)(), adapter))
        } else {
            None
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::FetchPolicy;
    use crate::report::ProbeStatus;

    #[test]
    fn registry_contains_all_first_batch_sites() {
        let ids: Vec<_> = adapter_descriptors()
            .into_iter()
            .map(|descriptor| descriptor.adapter_id)
            .collect();
        assert_eq!(
            ids,
            vec![
                "hanimeone",
                "jmcomic",
                "bilibili-manga",
                "manhuagui",
                "wnacg",
                "hitomi",
                "copymanga"
            ]
        );
    }

    #[test]
    fn live_entries_still_accept_offline_boundary_fixtures() {
        for descriptor in adapter_descriptors()
            .into_iter()
            .filter(|item| probe_only_adapter(&item.adapter_id).is_some())
        {
            let adapter = create_adapter(&descriptor.adapter_id).unwrap();
            assert!(adapter.matches_url(&descriptor.fixture_url));
            assert!(adapter.live_site().is_some());
            assert_eq!(descriptor.status, AdapterStatus::Implemented);
            assert_eq!(descriptor.capabilities, adapter.capabilities());
            let report = adapter
                .probe_html(&descriptor.fixture_url, "", &FetchPolicy::offline())
                .unwrap();
            assert_eq!(report.status, ProbeStatus::Unavailable);
            assert!(report
                .stage_receipts
                .iter()
                .any(|receipt| receipt.status == ProbeStatus::Unavailable));
            serde_json::to_string(&report).unwrap();
        }
    }

    #[test]
    fn url_router_rejects_unregistered_hosts() {
        assert!(adapter_for_url("https://example.invalid/comic/123").is_none());
        assert!(adapter_for_url("https://manga.bilibili.com/detail/mc12345").is_some());
    }

    #[test]
    fn structured_contract_fixtures_check_boundaries_and_receipts() {
        let fixtures = [
            "bilibili-manga",
            "manhuagui",
            "wnacg",
            "hitomi",
            "copymanga",
        ];
        for id in fixtures {
            let path = format!(
                "{}/../../fixtures/adapters/{id}.json",
                env!("CARGO_MANIFEST_DIR")
            );
            let fixture: serde_json::Value = serde_json::from_str(
                &std::fs::read_to_string(path).expect("adapter contract fixture exists"),
            )
            .expect("adapter contract fixture is JSON");
            let adapter = probe_only_adapter(id).expect("probe-only adapter is registered");
            assert_eq!(fixture["contract_version"], "find-book.adapter.v1");
            assert_eq!(fixture["adapter_id"], id);
            assert_eq!(
                fixture["expected_registration_status"],
                serde_json::to_value(descriptor(id).unwrap().status).unwrap()
            );
            let source_url = fixture["source_url"].as_str().unwrap();
            let work_id = fixture["work_id"].as_str().unwrap();
            assert_eq!(
                adapter.extract_work_id(source_url).as_deref(),
                Some(work_id)
            );
            for url in fixture["chapter_entry_urls"].as_array().unwrap() {
                assert!(adapter.is_chapter_entry_url(url.as_str().unwrap(), work_id));
            }
            for url in fixture["rejected_urls"].as_array().unwrap() {
                let url = url.as_str().unwrap();
                assert!(!adapter.matches_url(url) || !adapter.is_work_entry_url(url, work_id));
                assert!(!adapter.is_chapter_entry_url(url, work_id));
            }
            let report = adapter
                .probe_html(source_url, "", &FetchPolicy::offline())
                .expect("probe-only report is executable");
            assert_eq!(report.status, ProbeStatus::Unavailable);
            assert_eq!(report.contract_version, "find-book.adapter.v1");
            serde_json::to_string(&report).expect("adapter.v1 JSON serialization");
        }
    }
}
