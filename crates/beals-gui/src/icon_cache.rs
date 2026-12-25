//! Keeps the icons that an app has read, and frees those that it doesn't need any more.

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::{App, RenderImage};

/// Far more programs than a list shows at once.
const LIMIT: usize = 256;

/// Icons by what they are of, such as a program's path. GPUI keeps each image it has drawn until `App::drop_image`. This
/// calls it for those that left the cache, once nothing else holds them: one that a view still shows would be uploaded
/// again, and then stay for good.
#[derive(Default)]
pub struct IconCache {
    icons: HashMap<String, Option<Arc<RenderImage>>>,
    /// Those that left, and may still be shown.
    left: Vec<Arc<RenderImage>>,
}

impl IconCache {
    /// The icon of `key`. `Some(None)` if it has none, so that the app needn't look for one again. On Windows, where paths and
    /// app ids do the same, upper and lower case are one key.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<Option<Arc<RenderImage>>> {
        self.icons.get(&folded(key)).cloned()
    }

    /// Keeps `icon` for `key`, in place of the one before. A full cache is emptied first.
    pub fn insert(&mut self, key: &str, icon: Option<Arc<RenderImage>>, cx: &mut App) {
        let key = folded(key);
        if self.icons.len() >= LIMIT && !self.icons.contains_key(&key) {
            let all = self.icons.drain();
            self.left.extend(all.filter_map(|(_, icon)| icon));
        }
        self.left.extend(self.icons.insert(key, icon).flatten());
        self.free(cx);
    }

    /// Frees this one too when nothing holds it any more: an image that isn't of a key, such as a window's own icon. It does
    /// nothing to one that is in the cache.
    pub fn retire(&mut self, icon: Arc<RenderImage>, cx: &mut App) {
        self.left.push(icon);
        self.free(cx);
    }

    /// Frees what left the cache and isn't shown any more. [`IconCache::insert`] and [`IconCache::retire`] do it as well, so
    /// this is only for an app that has let go of many at once, such as when it closes a list.
    pub fn free(&mut self, cx: &mut App) {
        // Twice in here, one would hold the other.
        self.left.sort_by_key(Arc::as_ptr);
        self.left.dedup_by(|a, b| Arc::ptr_eq(a, b));
        for icon in self
            .left
            .extract_if(.., |icon| Arc::strong_count(icon) == 1)
        {
            cx.drop_image(icon, None);
        }
    }
}

fn folded(key: &str) -> String {
    match cfg!(windows) {
        true => key.to_lowercase(),
        false => key.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Weak};

    use beals_platform::Icon;
    use gpui_kit::{RenderImage, TestAppContext};

    use super::{IconCache, LIMIT};
    use crate::icon_image;

    fn icon() -> Arc<RenderImage> {
        let icon = Icon {
            width: 1,
            height: 1,
            bgra: vec![0; 4],
        };
        icon_image(icon).unwrap()
    }

    fn is_there(icon: &Weak<RenderImage>) -> bool {
        icon.strong_count() > 0
    }

    #[gpui_kit::test]
    fn a_replaced_icon_is_freed_once_nothing_shows_it(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let mut cache = IconCache::default();
            let shown = icon();
            cache.insert("a", Some(shown.clone()), cx);
            cache.insert("a", Some(icon()), cx);
            let old = Arc::downgrade(&shown);
            cache.free(cx);
            assert!(cache.left.len() == 1, "a view has it");
            drop(shown);
            assert!(is_there(&old));
            cache.free(cx);
            assert!(!is_there(&old));
        });
    }

    #[gpui_kit::test]
    fn a_full_cache_is_emptied(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let mut cache = IconCache::default();
            // As the default icon of programs without one.
            let (all, own) = (icon(), icon());
            let first = Arc::downgrade(&own);
            cache.insert("0", Some(own), cx);
            for n in 1..LIMIT {
                cache.insert(&n.to_string(), Some(all.clone()), cx);
            }
            cache.insert("1", Some(all.clone()), cx);
            assert!(is_there(&first), "not one more key");
            cache.insert("more", None, cx);
            assert!(!is_there(&first));
            assert!(cache.get("0").is_none());
            assert!(matches!(cache.get("more"), Some(None)));
            // Many keys had this one, and the app still does.
            let last = Arc::downgrade(&all);
            drop(all);
            cache.free(cx);
            assert!(!is_there(&last));
        });
    }

    #[gpui_kit::test]
    fn one_that_two_keys_share_goes_with_the_last(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let mut cache = IconCache::default();
            let icon = icon();
            let shared = Arc::downgrade(&icon);
            cache.insert("a", Some(icon.clone()), cx);
            cache.insert("b", Some(icon), cx);
            cache.insert("a", None, cx);
            assert!(is_there(&shared));
            cache.retire(cache.get("b").unwrap().unwrap(), cx);
            assert!(is_there(&shared), "it is in the cache");
            cache.insert("b", None, cx);
            assert!(!is_there(&shared));
        });
    }

    #[test]
    fn case_counts_where_paths_have_it() {
        let mut cache = IconCache::default();
        cache.icons.insert(super::folded("A.exe"), None);
        assert_eq!(cache.get("a.EXE").is_some(), cfg!(windows));
    }
}
