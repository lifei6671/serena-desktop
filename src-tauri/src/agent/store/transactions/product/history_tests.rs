use super::*;

/// 在已冻结的 v14 schema 上验证索引迁移，避免用当前 schema 假装旧库。
fn legacy_v14() -> Connection {
    let connection = Connection::open_in_memory().unwrap();
    for schema in [
        SCHEMA_V1, SCHEMA_V2, SCHEMA_V3, SCHEMA_V4, SCHEMA_V5, SCHEMA_V6, SCHEMA_V7, SCHEMA_V8,
        SCHEMA_V9, SCHEMA_V10, SCHEMA_V11, SCHEMA_V12, SCHEMA_V13, SCHEMA_V14,
    ] {
        connection.execute_batch(schema).unwrap();
    }
    connection.pragma_update(None, "user_version", 14).unwrap();
    connection
}

/// 创建同时间戳、跨项目及大正文记录，覆盖真实历史分页的数据形态。
fn insert_history(connection: &mut Connection, n: usize, payload: Option<&str>) {
    let request = canonicalize_request(
        serde_json::from_value::<CreateExecutionInput>(serde_json::json!({
            "agent_id": format!("agent-{n}"), "request_key": "key", "prompt": "任务",
            "execution_profile": {}, "workspace_id": "workspace",
            "canonical_workspace_root": if n.is_multiple_of(2) { "root-a" } else { "root-b" },
            "mode": "workspace_write"
        }))
        .unwrap(),
    )
    .unwrap();
    let transaction = connection.transaction().unwrap();
    insert_execution(
        &transaction,
        &format!("e{n:02}"),
        100 + (n / 3) as i64,
        &request,
    )
    .unwrap();
    transaction
        .execute(
            "UPDATE executions SET final_result_json=?2 WHERE id=?1",
            params![format!("e{n:02}"), payload],
        )
        .unwrap();
    transaction.commit().unwrap();
}

/// 验证 v14 升级保留原始正文且重开后维持完整的覆盖索引。
#[test]
fn v15_history_migration_preserves_payload_and_is_idempotent() {
    let mut connection = legacy_v14();
    let payload = "大正文".repeat(1024);
    insert_history(&mut connection, 0, Some(&payload));
    for _ in 0..2 {
        migrate(&mut connection).unwrap();
        assert_eq!(
            connection
                .pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
                .unwrap(),
            15
        );
        assert_eq!(
            execution_record(&connection, "e00")
                .unwrap()
                .unwrap()
                .final_result_json
                .as_deref(),
            Some(payload.as_str())
        );
        let count: i64 = connection.query_row(
            "SELECT count(*) FROM sqlite_schema WHERE type='index' AND name IN ('executions_history_created','executions_history_workspace_created','executions_history_cursor')",
            [], |row| row.get(0),
        ).unwrap();
        assert_eq!(count, 3);
    }
}

/// 后续索引失败必须回滚先建索引与版本，不能留下半完成迁移。
#[test]
fn v15_history_migration_rolls_back_all_indexes_on_failure() {
    let mut connection = legacy_v14();
    connection
        .execute_batch("CREATE TABLE executions_history_workspace_created(value TEXT)")
        .unwrap();
    assert!(migrate(&mut connection).is_err());
    assert_eq!(
        connection
            .pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
            .unwrap(),
        14
    );
    assert_eq!(
        connection
            .query_row(
                "SELECT count(*) FROM sqlite_schema WHERE name='executions_history_created'",
                [],
                |row| row.get::<_, i64>(0)
            )
            .unwrap(),
        0
    );
}

/// 逐页读取的结果必须与全局排序一致，同时间戳不能遗漏或重复。
#[tokio::test]
async fn indexed_history_pages_preserve_ties_workspace_filters_and_missing_cursor_errors() {
    let directory = tempfile::tempdir().unwrap();
    let store = StateStore::open(directory.path().into()).await.unwrap();
    {
        let mut connection = store.connection.lock().unwrap();
        for n in 0..16 {
            insert_history(&mut connection, n, None);
        }
    }
    for root in [None, Some("root-a"), Some("root-b"), Some("empty-root")] {
        let expected = (0..16)
            .rev()
            .filter(|n| {
                root.is_none() || root == Some(if n % 2 == 0 { "root-a" } else { "root-b" })
            })
            .map(|n| format!("e{n:02}"))
            .collect::<Vec<_>>();
        let mut actual = Vec::new();
        let mut cursor = None;
        loop {
            let mut page = store
                .product_history_ids(cursor, root.map(str::to_owned))
                .await
                .unwrap();
            let has_more = page.len() > 5;
            page.truncate(5);
            cursor = page.last().cloned();
            actual.extend(page);
            if !has_more {
                break;
            }
        }
        assert_eq!(actual, expected, "workspace={root:?}");
    }
    assert!(
        store
            .product_history_ids(Some("missing".into()), None)
            .await
            .is_err()
    );
}

/// 用真实执行计划防止分页退回大正文表扫描或临时排序。
#[test]
fn history_queries_use_covering_indexes_and_seek_after_cursor() {
    let mut connection = legacy_v14();
    migrate(&mut connection).unwrap();
    let cases: [(&str, Vec<rusqlite::types::Value>, bool); 5] = [
        (HISTORY_GLOBAL_FIRST, Vec::new(), false),
        (
            HISTORY_GLOBAL_NEXT,
            vec![123.into(), "e00".to_owned().into()],
            true,
        ),
        (
            HISTORY_WORKSPACE_FIRST,
            vec!["root-a".to_owned().into()],
            true,
        ),
        (
            HISTORY_WORKSPACE_NEXT,
            vec![
                "root-a".to_owned().into(),
                123.into(),
                "e00".to_owned().into(),
            ],
            true,
        ),
        (HISTORY_CURSOR_KEY, vec!["e00".to_owned().into()], true),
    ];
    for (sql, values, seek) in cases {
        let mut query = connection
            .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
            .unwrap();
        let plan = query
            .query_map(rusqlite::params_from_iter(values), |row| {
                row.get::<_, String>(3)
            })
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap()
            .join("\n");
        assert!(plan.contains("COVERING INDEX"), "{sql}: {plan}");
        assert!(!plan.contains("TEMP B-TREE"), "{sql}: {plan}");
        if seek {
            assert!(plan.contains("SEARCH executions"), "{sql}: {plan}");
        }
    }
}

/// 列表不装载正文，但结果存在性与完整读取必须保持一致。
#[tokio::test]
async fn summary_omits_large_result_without_changing_presence_or_full_record_contract() {
    let directory = tempfile::tempdir().unwrap();
    let store = StateStore::open(directory.path().into()).await.unwrap();
    let payload = "正文".repeat(512 * 1024);
    {
        let mut connection = store.connection.lock().unwrap();
        insert_history(&mut connection, 0, Some(&payload));
        insert_history(&mut connection, 1, None);
        insert_history(&mut connection, 2, Some(""));
        connection.execute(
            "UPDATE executions SET provider='codebuddy',task_role='review',effective_execution_profile_json=?1 WHERE id='e00'",
            [r#"{"model":"fixture-effective"}"#],
        ).unwrap();
    }
    for (n, expected) in [(0, Some(payload.as_str())), (1, None), (2, Some(""))] {
        let id = format!("e{n:02}");
        let full = store
            .product_read(Some(id.clone()), None, None, 1)
            .await
            .unwrap()
            .pop()
            .unwrap();
        let summary = store
            .product_read_with_result(Some(id), None, None, 1, false)
            .await
            .unwrap()
            .pop()
            .unwrap();
        assert_eq!(full.execution.final_result_json.as_deref(), expected);
        assert_eq!(summary.result_available, expected.is_some());
        assert_eq!(full.result_available, summary.result_available);
        assert_eq!(full.task_role, summary.task_role);
        if n == 0 {
            assert_eq!(summary.task_role, "review");
            assert_eq!(summary.execution.provider, "codebuddy");
            assert_eq!(
                summary
                    .execution
                    .effective_execution_profile_json
                    .as_deref(),
                Some(r#"{"model":"fixture-effective"}"#)
            );
        }
        assert!(summary.execution.final_result_json.is_none());
        let mut metadata = full.execution;
        metadata.final_result_json = None;
        assert_eq!(summary.execution, metadata);
    }
}

/// 真实快照性能探针只复制及修改临时库，不读取或打印任务正文。
#[cfg(windows)]
#[test]
#[ignore = "需要 SERENA_HISTORY_BENCH_DB 指向用户单独生成的 v14 一致性单文件快照"]
fn perf_history_snapshot() {
    use std::time::Instant;
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, GetProcessIoCounters, IO_COUNTERS,
    };

    /// 读取当前测试进程的原生累计 I/O，包含命中文件缓存的逻辑读取。
    fn counters() -> IO_COUNTERS {
        let mut counters = IO_COUNTERS::default();
        // SAFETY: 当前进程伪句柄有效，输出缓冲区是对应 Win32 POD 结构。
        assert_ne!(
            unsafe { GetProcessIoCounters(GetCurrentProcess(), &mut counters) },
            0
        );
        counters
    }

    /// 统计固定查询的耗时与读取增量；调用方只比较结果，不输出任务标识。
    fn measure<T>(label: &str, operation: impl FnOnce() -> T) -> T {
        let before = counters();
        let start = Instant::now();
        let result = operation();
        let elapsed = start.elapsed();
        let after = counters();
        println!(
            "{label}: elapsed_ms={:.3} read_bytes={} read_operations={}",
            elapsed.as_secs_f64() * 1000.0,
            after.ReadTransferCount - before.ReadTransferCount,
            after.ReadOperationCount - before.ReadOperationCount,
        );
        result
    }

    /// 保留优化前的精确 SQL，作为同一份快照上的对照。
    fn old_history(connection: &Connection, root: Option<&str>) -> Vec<String> {
        connection.prepare(
            "SELECT id FROM executions WHERE (?1 IS NULL OR created_at<?1 OR (created_at=?1 AND id<?2)) AND (?3 IS NULL OR canonical_workspace_root=?3) ORDER BY created_at DESC,id DESC LIMIT 6",
        ).unwrap().query_map(params![Option::<i64>::None, Option::<String>::None, root], |row| row.get(0)).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap()
    }

    /// 旧列表路径除了查 ID，还会为前五项装载完整执行记录及正文。
    fn old_page(connection: &Connection, root: Option<&str>) -> Vec<(String, bool)> {
        old_history(connection, root)
            .into_iter()
            .take(5)
            .map(|id| {
                let record = execution_record(connection, &id).unwrap().unwrap();
                (record.id, record.final_result_json.is_some())
            })
            .collect()
    }

    /// 新列表对照执行真实 Store 分页及摘要投影，不创建可恢复 Runtime 的服务。
    fn new_page(store: &StateStore, root: Option<&str>) -> Vec<(String, bool)> {
        tauri::async_runtime::block_on(async {
            let ids = store
                .product_history_ids(None, root.map(str::to_owned))
                .await
                .unwrap();
            let mut rows = Vec::new();
            for id in ids.into_iter().take(5) {
                let snapshot = store
                    .product_read_with_result(Some(id), None, None, 1, false)
                    .await
                    .unwrap()
                    .pop()
                    .unwrap();
                assert!(snapshot.execution.final_result_json.is_none());
                rows.push((snapshot.execution.id, snapshot.result_available));
            }
            rows
        })
    }

    let snapshot =
        PathBuf::from(std::env::var_os("SERENA_HISTORY_BENCH_DB").expect("缺少一致性快照路径"));
    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("agent-state.db");
    std::fs::copy(snapshot, &database).unwrap();
    let mut connection = Connection::open(&database).unwrap();
    let version: i64 = connection
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    // 迁移基准必须确实执行 v14→v15，拒绝把已升级快照的空操作误报为迁移验证。
    assert_eq!(version, 14, "性能探针需要 v14 一致性快照");
    let roots = connection.prepare("SELECT DISTINCT canonical_workspace_root FROM executions ORDER BY canonical_workspace_root").unwrap().query_map([], |row| row.get::<_, String>(0)).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();
    connection.execute_batch("PRAGMA shrink_memory").unwrap();
    let expected = measure("baseline_global", || old_history(&connection, None));
    connection.execute_batch("PRAGMA shrink_memory").unwrap();
    let expected_roots = measure("baseline_workspace_round", || {
        roots
            .iter()
            .map(|root| old_history(&connection, Some(root)))
            .collect::<Vec<_>>()
    });
    connection.execute_batch("PRAGMA shrink_memory").unwrap();
    let expected_page = measure("baseline_store_global_page", || old_page(&connection, None));
    connection.execute_batch("PRAGMA shrink_memory").unwrap();
    let expected_root_pages = measure("baseline_store_workspace_round", || {
        roots
            .iter()
            .map(|root| old_page(&connection, Some(root)))
            .collect::<Vec<_>>()
    });
    migrate(&mut connection).unwrap();
    println!("schema_version={version} migration_to_v15_exercised=true");
    let store = StateStore {
        connection: Arc::new(Mutex::new(connection)),
        database_identity: database,
        observability_faults: Arc::new(Mutex::new(std::collections::HashSet::new())),
    };
    store
        .connection
        .lock()
        .unwrap()
        .execute_batch("PRAGMA shrink_memory")
        .unwrap();
    let actual = measure("optimized_global", || {
        tauri::async_runtime::block_on(store.product_history_ids(None, None)).unwrap()
    });
    assert_eq!(actual, expected);
    store
        .connection
        .lock()
        .unwrap()
        .execute_batch("PRAGMA shrink_memory")
        .unwrap();
    let actual_roots = measure("optimized_workspace_round", || {
        roots
            .iter()
            .map(|root| {
                tauri::async_runtime::block_on(store.product_history_ids(None, Some(root.clone())))
                    .unwrap()
            })
            .collect::<Vec<_>>()
    });
    assert_eq!(actual_roots, expected_roots);
    store
        .connection
        .lock()
        .unwrap()
        .execute_batch("PRAGMA shrink_memory")
        .unwrap();
    let actual_page = measure("optimized_store_global_page", || new_page(&store, None));
    assert_eq!(actual_page, expected_page);
    store
        .connection
        .lock()
        .unwrap()
        .execute_batch("PRAGMA shrink_memory")
        .unwrap();
    let actual_root_pages = measure("optimized_store_workspace_round", || {
        roots
            .iter()
            .map(|root| new_page(&store, Some(root)))
            .collect::<Vec<_>>()
    });
    assert_eq!(actual_root_pages, expected_root_pages);
    if let Some(cursor) = actual.get(4) {
        measure("optimized_next_page", || {
            tauri::async_runtime::block_on(store.product_history_ids(Some(cursor.clone()), None))
                .unwrap()
        });
    }
    println!(
        "workspace_count={} first_page_results_equal=true",
        roots.len()
    );
}
