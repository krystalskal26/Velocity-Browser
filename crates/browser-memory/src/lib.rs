use browser_core::Tab;
use parking_lot::RwLock;
use std::{collections::HashMap, sync::Arc, time::Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Activity {
    Active,
    Background,
    Frozen,
}

#[derive(Clone, Default)]
pub struct TabMemoryManager {
    state: Arc<RwLock<HashMap<u64, TabState>>>,
}

#[derive(Debug, Clone)]
struct TabState {
    activity: Activity,
    last_used: Instant,
    audible: bool,
    unsaved_data: bool,
}

impl TabMemoryManager {
    pub fn register(&self, tab: &Tab) {
        self.state.write().insert(
            tab.id,
            TabState {
                activity: Activity::Active,
                last_used: Instant::now(),
                audible: false,
                unsaved_data: false,
            },
        );
    }
    pub fn touch(&self, id: u64) {
        if let Some(item) = self.state.write().get_mut(&id) {
            item.last_used = Instant::now();
            item.activity = Activity::Active;
        }
    }
    pub fn set_audio(&self, id: u64, audible: bool) {
        if let Some(item) = self.state.write().get_mut(&id) {
            item.audible = audible;
        }
    }
    pub fn set_unsaved_data(&self, id: u64, unsaved_data: bool) {
        if let Some(item) = self.state.write().get_mut(&id) {
            item.unsaved_data = unsaved_data;
        }
    }
    pub fn freeze_candidates(&self, active_tab: u64, max_background: usize) -> Vec<u64> {
        let mut candidates: Vec<_> = self
            .state
            .read()
            .iter()
            .filter(|(id, item)| {
                **id != active_tab
                    && !item.audible
                    && !item.unsaved_data
                    && item.activity != Activity::Frozen
            })
            .map(|(id, item)| (*id, item.last_used))
            .collect();
        candidates.sort_by_key(|(_, last_used)| *last_used);
        candidates
            .into_iter()
            .take(max_background)
            .map(|(id, _)| id)
            .collect()
    }
    pub fn mark_frozen(&self, id: u64) {
        if let Some(item) = self.state.write().get_mut(&id) {
            item.activity = Activity::Frozen;
        }
    }
}
