//! REST v3 task reads and writes.

use serde_json::{json, Value};

use super::restv3::{self, GetParams, ListParams};
use crate::{Client, Error, Id, Result};

record! {
    /// Selected task fields. Related objects are available in `raw`.
    Task, false, {
        id: Id => "id",
        title: String => "title",
        description: String => "description",
        status: String => "status",
        priority: String => "priority",
        deadline: String => "deadline",
        creator_id: Id => "creatorId",
        responsible_id: Id => "responsibleId",
        group_id: Id => "groupId",
    }
}

record! {
    /// The current user's permissions on a task result.
    TaskResultRights, false, {
        edit: bool => "edit",
        remove: bool => "remove",
    }
}

record! {
    /// A task result. The related `author` object, when selected, is in `raw`.
    TaskResult, false, {
        id: Id => "id",
        task_id: Id => "taskId",
        text: String => "text",
        author_id: Id => "authorId",
        created_at: String => "createdAt",
        updated_at: String => "updatedAt",
        status: String => "status",
        file_ids: Vec<Id> => "fileIds",
        rights: TaskResultRights => "rights",
        message_id: Id => "messageId",
    }
}

impl TaskResult {
    fn check_id(&self) -> Result<()> {
        if self.id.is_none_or(|id| id.get() == 0) {
            return Err(Error::Protocol("expected a positive task result ID"));
        }
        Ok(())
    }

    fn check_task(&self, task_id: Id) -> Result<()> {
        if self.task_id.is_some_and(|id| id != task_id) {
            return Err(Error::Protocol("unexpected task result taskId"));
        }
        Ok(())
    }
}

write_fields! {
    /// Optional task fields. Dates use ISO 8601. Use `extra` for explicit nulls.
    TaskFields {
        description: String => "description",
        priority: String => "priority",
        deadline: String => "deadline",
        start_plan: String => "startPlan",
        end_plan: String => "endPlan",
        group_id: Id => "groupId",
        stage_id: Id => "stageId",
        parent_id: Id => "parentId",
        needs_control: bool => "needsControl",
        allows_change_deadline: bool => "allowsChangeDeadline",
        allows_time_tracking: bool => "allowsTimeTracking",
        require_result: bool => "requireResult",
        file_ids: Vec<Id> => "fileIds",
        crm_item_ids: Vec<String> => "crmItemIds",
        mark: String => "mark",
    }
}

/// Required and optional fields for `tasks.task.add`.
#[derive(Clone)]
pub struct AddParams {
    /// Task title.
    pub title: String,
    /// User creating the task.
    pub creator_id: Id,
    /// User responsible for the task.
    pub responsible_id: Id,
    /// Additional task fields.
    pub fields: TaskFields,
}

impl AddParams {
    /// Set the required fields and leave the rest to the portal.
    pub fn new(title: impl Into<String>, creator_id: Id, responsible_id: Id) -> Self {
        Self {
            title: title.into(),
            creator_id,
            responsible_id,
            fields: TaskFields::default(),
        }
    }
}

/// Changes to send with `tasks.task.update`. Omitted fields stay unchanged.
#[derive(Clone, Default)]
pub struct UpdateParams {
    /// Replacement task title.
    pub title: Option<String>,
    /// New responsible user.
    pub responsible_id: Option<Id>,
    /// Additional fields to change.
    pub fields: TaskFields,
}

/// REST v3 task methods. Obtain with [`Client::tasks`].
pub struct Tasks<'a>(pub(super) &'a Client);

impl Tasks<'_> {
    /// Fetch one task with `tasks.task.get`.
    pub async fn get(&self, params: &GetParams) -> Result<Task> {
        restv3::get_by_id(self.0, "tasks.task.get", params, |row: &Task| row.id).await
    }

    /// Fetch one page with `tasks.task.list`.
    pub async fn list(&self, params: &ListParams) -> Result<Vec<Task>> {
        restv3::list(self.0, "tasks.task.list", params).await
    }

    /// Create a task with `tasks.task.add` and return the new task.
    pub async fn add(&self, params: &AddParams) -> Result<Task> {
        let mut fields = params.fields.values();
        fields.insert("title".into(), json!(params.title));
        fields.insert("creatorId".into(), json!(params.creator_id));
        fields.insert("responsibleId".into(), json!(params.responsible_id));
        let task: Task = restv3::add_item(self.0, "tasks.task.add", fields).await?;
        if task.id.is_none_or(|id| id.get() == 0) {
            return Err(Error::Protocol("expected a positive result.item.id"));
        }
        Ok(task)
    }

    /// Apply `tasks.task.update` and return the server's boolean flag.
    pub async fn update(&self, id: Id, params: &UpdateParams) -> Result<bool> {
        let mut fields = params.fields.values();
        if let Some(title) = &params.title {
            fields.insert("title".into(), json!(title));
        }
        if let Some(responsible) = params.responsible_id {
            fields.insert("responsibleId".into(), json!(responsible));
        }
        restv3::update(self.0, "tasks.task.update", id, fields).await
    }

    /// Delete a task by task ID with `tasks.task.delete`. Return the server's flag.
    pub async fn delete(&self, id: Id) -> Result<bool> {
        restv3::delete(self.0, "tasks.task.delete", id).await
    }

    /// Read one page with `tasks.task.result.list`. The required equality
    /// filter on `taskId` is supplied here. Use `params.filter` for other fields.
    pub async fn result_list(&self, task_id: Id, params: &ListParams) -> Result<Vec<TaskResult>> {
        const METHOD: &str = "tasks.task.result.list";
        restv3::check_request(self.0, METHOD, Some(task_id))?;
        let mut params = params.clone();
        let filter = params.filter.get_or_insert_default();
        if filter.iter().any(filters_task_id) {
            return Err(Error::Params(
                "taskId is already supplied by result_list".into(),
            ));
        }
        filter.insert(0, json!(["taskId", task_id]));
        let rows: Vec<TaskResult> = restv3::list(self.0, METHOD, &params).await?;
        for row in &rows {
            row.check_id()?;
            row.check_task(task_id)?;
        }
        Ok(rows)
    }

    /// Add non-empty text with `tasks.task.result.add` and return the created result.
    pub async fn result_add(&self, task_id: Id, text: &str) -> Result<TaskResult> {
        const METHOD: &str = "tasks.task.result.add";
        restv3::check_request(self.0, METHOD, Some(task_id))?;
        check_text(text)?;
        let item = self
            .write_result(METHOD, json!({"fields":{"taskId":task_id,"text":text}}))
            .await?;
        item.check_task(task_id)?;
        Ok(item)
    }

    /// Create a result from an existing task chat message with
    /// `tasks.task.result.addfromchatmessage`. Reusing a message creates another
    /// result. Check the task's results by `messageId` before repeating a call.
    pub async fn result_add_from_chat_message(&self, message_id: Id) -> Result<TaskResult> {
        const METHOD: &str = "tasks.task.result.addfromchatmessage";
        restv3::check_request(self.0, METHOD, Some(message_id))?;
        let item = self
            .write_result(METHOD, json!({"fields":{"messageId":message_id}}))
            .await?;
        if item.message_id != Some(message_id) {
            return Err(Error::Protocol("unexpected task result messageId"));
        }
        Ok(item)
    }

    /// Replace the text of a result by result ID with `tasks.task.result.update`.
    pub async fn result_update(&self, id: Id, text: &str) -> Result<TaskResult> {
        const METHOD: &str = "tasks.task.result.update";
        restv3::check_request(self.0, METHOD, Some(id))?;
        check_text(text)?;
        let item = self
            .write_result(METHOD, json!({"id":id,"fields":{"text":text}}))
            .await?;
        if item.id != Some(id) {
            return Err(Error::Protocol("unexpected task result ID"));
        }
        Ok(item)
    }

    /// Delete a result by result ID with `tasks.task.result.delete`.
    /// Administrators may receive `true` even when the result did not exist.
    pub async fn result_delete(&self, id: Id) -> Result<bool> {
        restv3::delete(self.0, "tasks.task.result.delete", id).await
    }

    async fn write_result(&self, method: &'static str, params: Value) -> Result<TaskResult> {
        let item: TaskResult = restv3::write_item(self.0, method, &params).await?;
        item.check_id()?;
        Ok(item)
    }
}

fn filters_task_id(condition: &Value) -> bool {
    condition.get(0).and_then(Value::as_str) == Some("taskId")
        || condition
            .get("conditions")
            .and_then(Value::as_array)
            .is_some_and(|group| group.iter().any(filters_task_id))
}

fn check_text(text: &str) -> Result<()> {
    if text.is_empty() {
        return Err(Error::Params("expected non-empty task result text".into()));
    }
    Ok(())
}

#[cfg(doctest)]
#[doc = include_str!("../../docs/typed-task-actions.md")]
struct TaskActionsGuide;
