-- 历史分页通过覆盖索引读取排序键，避免扫描正文及其溢出页面。
CREATE INDEX executions_history_created
ON executions(created_at DESC, id DESC);
CREATE INDEX executions_history_workspace_created
ON executions(canonical_workspace_root, created_at DESC, id DESC);
-- 游标只携带 ID；解析时间键时同样避免回到包含大正文的表记录。
CREATE INDEX executions_history_cursor
ON executions(id, created_at);
