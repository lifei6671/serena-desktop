use super::v13_migration::{assert_version, frozen_v12_connection, schema_objects, table_values};
use super::*;
use std::collections::BTreeMap;

/// 从冻结 v12 数据与真实 v13/v14 DDL 构造有多 Provider 证据的旧库。
fn frozen_v14_connection(path: &std::path::Path) -> Connection {
    let connection = frozen_v12_connection(path);
    connection.execute_batch(SCHEMA_V13).unwrap();
    connection.execute_batch(SCHEMA_V14).unwrap();
    connection.pragma_update(None, "user_version", 14).unwrap();
    let id: String = connection
        .query_row(
            "SELECT id FROM executions WHERE runtime_instance_id IS NULL ORDER BY id LIMIT 1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    connection.execute(
        "UPDATE executions SET provider='codebuddy',task_role='review',effective_execution_profile_json=?2 WHERE id=?1",
        params![id, r#"{"model":"fixture-effective"}"#],
    ).unwrap();
    connection.execute(
        "INSERT INTO codebuddy_execution_state (execution_id,conversation_request_id,prompt_state,recovery_state,revision,created_at,updated_at)
         VALUES (?1,'01900000000070008000000000000001','prepared','not_attempted',1,1,1)",
        [id],
    ).unwrap();
    check_foreign_keys(&connection).unwrap();
    connection
}

/// 单表按命名列保存的原始值，避免迁移比较依赖列顺序。
type TableValues = BTreeMap<String, Vec<rusqlite::types::Value>>;

/// 对每张表的每列做原值快照，包含私有 Provider、Usage、Command 与 Work 历史。
fn all_table_values(connection: &Connection) -> BTreeMap<String, TableValues> {
    schema_objects(connection)
        .into_iter()
        .filter(|(kind, _, _)| kind == "table")
        .map(|(_, name, _)| {
            let values = table_values(connection, &name);
            (name, values)
        })
        .collect()
}

/// v14 到 v15 仅新增三个索引，所有原对象及所有表字段值都必须保留。
#[test]
fn v14_to_v15_preserves_every_table_column_and_schema_object_after_reopen() {
    let directory = tempfile::tempdir().unwrap();
    let mut connection = frozen_v14_connection(&directory.path().join("agent-state.db"));
    assert_version(&connection, 14);
    let objects = schema_objects(&connection);
    let values = all_table_values(&connection);
    assert!(!values["codebuddy_execution_state"]["execution_id"].is_empty());
    assert!(
        values["executions"]["effective_execution_profile_json"]
            .iter()
            .any(|value| *value != rusqlite::types::Value::Null)
    );
    migrate(&mut connection).unwrap();
    drop(connection);
    for _ in 0..2 {
        let store = open(directory.path());
        let connection = store.connection.lock().unwrap();
        assert_version(&connection, 15);
        assert_eq!(all_table_values(&connection), values);
        let after = schema_objects(&connection);
        for object in &objects {
            assert!(after.contains(object), "历史对象被改写: {}", object.1);
        }
        let additions = after
            .iter()
            .filter(|object| !objects.contains(object))
            .collect::<Vec<_>>();
        assert_eq!(additions.len(), 3);
        assert!(
            additions
                .iter()
                .all(|object| object.0 == "index" && object.1.starts_with("executions_history_"))
        );
        check_foreign_keys(&connection).unwrap();
    }
}

/// 索引冲突必须整体回滚 DDL、版本及全部数据，并恢复连接外键策略。
#[test]
fn v15_failure_preserves_entire_v14_database_and_foreign_key_policy() {
    let directory = tempfile::tempdir().unwrap();
    let mut connection = frozen_v14_connection(&directory.path().join("agent-state.db"));
    connection.execute_batch("CREATE TABLE executions_history_workspace_created(sentinel TEXT); INSERT INTO executions_history_workspace_created VALUES('preserve')").unwrap();
    let objects = schema_objects(&connection);
    let values = all_table_values(&connection);
    let error = migrate(&mut connection).unwrap_err();
    assert!(
        error.contains("already a table named executions_history_workspace_created"),
        "{error}"
    );
    assert_version(&connection, 14);
    assert_eq!(schema_objects(&connection), objects);
    assert_eq!(all_table_values(&connection), values);
    check_foreign_keys(&connection).unwrap();
}
