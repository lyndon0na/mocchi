//! 分页合并：把接口返回的一页并入本地列表，并维护下一页游标。

/// 合并一页数据后的分页状态，对应 QML 上的 `total` / `offset` / `hasMore`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PageCursor {
    pub total: i32,
    pub offset: i32,
    pub has_more: bool,
}

/// `offset == 0` 时替换整页，其余分页按 `same` 去重后追加。
///
/// `offset` 是这一页在服务端结果里的起点；下一页游标按实际消费的条数
/// 前进，不能再用本地累计条数相加，否则会跳过整页。
pub fn merge_page<T>(
    items: &mut Vec<T>,
    incoming: impl IntoIterator<Item = T>,
    offset: i32,
    total: i32,
    same: impl Fn(&T, &T) -> bool,
) -> PageCursor {
    if offset == 0 {
        items.clear();
    }
    let mut received = 0;
    for item in incoming {
        received += 1;
        if !items.iter().any(|existing| same(existing, &item)) {
            items.push(item);
        }
    }
    let offset = offset.saturating_add(received);
    PageCursor {
        total,
        offset,
        has_more: offset < total,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq, Eq)]
    struct Item {
        id: i32,
    }

    fn same(left: &Item, right: &Item) -> bool {
        left.id == right.id
    }

    #[test]
    fn first_page_replaces_and_sets_cursor() {
        let mut items = vec![Item { id: 99 }];
        let cursor = merge_page(&mut items, vec![Item { id: 1 }, Item { id: 2 }], 0, 5, same);
        assert_eq!(items, vec![Item { id: 1 }, Item { id: 2 }]);
        assert_eq!(
            cursor,
            PageCursor {
                total: 5,
                offset: 2,
                has_more: true
            }
        );
    }

    #[test]
    fn later_page_appends_dedupes_and_advances() {
        let mut items = vec![Item { id: 1 }, Item { id: 2 }];
        let cursor = merge_page(&mut items, vec![Item { id: 2 }, Item { id: 3 }], 2, 4, same);
        assert_eq!(items, vec![Item { id: 1 }, Item { id: 2 }, Item { id: 3 }]);
        assert_eq!(
            cursor,
            PageCursor {
                total: 4,
                offset: 4,
                has_more: false
            }
        );
    }

    #[test]
    fn last_page_clears_has_more() {
        let mut items = vec![Item { id: 1 }, Item { id: 2 }];
        let cursor = merge_page(&mut items, Vec::new(), 2, 2, same);
        assert_eq!(cursor.offset, 2);
        assert!(!cursor.has_more);
    }
}
