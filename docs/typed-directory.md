# Users and departments in REST v1

Enable the `typed` Cargo feature and pass a configured `bitrix24::Client` for REST v1 to the examples. If the URL is for REST v3, all eight calls return `Error::V3Unsupported` with the method name before sending an HTTP request.

## Users

The methods are available through `client.user()`. Searching and reading fields require one of the scopes `user`, `user_brief`, `user_basic`. The scope determines which fields are available. Checking administrator permissions requires `basic`.

| SDK method | REST method and parameters | Value in `bitrix24::Result` |
| --- | --- | --- |
| `search(&user::SearchParams)` | [user.search](https://apidocs.bitrix24.com/api-reference/user/user-search.html) takes `FILTER`, `sort`, `order`, `select`, `ADMIN_MODE`, `IMAGE_RESIZE`, `start` | `user::GetResult` with `users: Vec<User>`, `next`, `total` |
| `fields()` | [user.fields](https://apidocs.bitrix24.com/api-reference/user/user-fields.html) without parameters | `BTreeMap<String, String>` with field codes and names, including the available `UF_USR_*` |
| `admin()` | [user.admin](https://apidocs.bitrix24.com/api-reference/common/users/user-admin.html) without parameters | `bool` for the current user |

To sort in `user.search` and `user.get`, set `sort` and `order` together. See the [description of user.get parameters](https://apidocs.bitrix24.com/api-reference/user/user-get.html).

`SearchParams::find` passes only `FIND` in `FILTER`. The search covers the first name, last name, middle name (`SECOND_NAME`), position and department name. To search by individual fields, use `SearchFilter::Fields`.

```no_run
use bitrix24::{Client, Result};
use bitrix24::typed::user::{GetResult, SearchFields, SearchFilter, SearchParams, UserType};

async fn find_people(client: &Client, text: &str) -> Result<GetResult> {
    client.user().search(&SearchParams {
        select: Some(vec!["ID".into(), "NAME".into(), "UF_DEPARTMENT".into()]),
        ..SearchParams::find(text)
    }).await
}

async fn find_writers(client: &Client) -> Result<GetResult> {
    let fields = SearchFields {
        work_position: Some("Editor".into()),
        department_name: Some("Documentation".into()),
        user_type: Some(UserType::Employee),
        ..Default::default()
    };
    client.user().search(&SearchParams {
        filter: Some(SearchFilter::Fields(fields)),
        ..Default::default()
    }).await
}
```

`SearchFields` also has `name`, `last_name` and `second_name`. For `USER_TYPE`, choose `Employee`, `Extranet` or `Email`. Pass additional [user.get](https://apidocs.bitrix24.com/api-reference/user/user-get.html) conditions through `extra`. If the same key is set both in a typed field and in `extra`, the typed value takes precedence. The `FIND` key in `extra` causes `Error::Params`. From `user.get`, the search inherits the photo size `image_resize` and the `start: Some(-1)` mode, which does not count the total number of records.

## Departments

The methods are available through `client.department()` with the `department` scope. Writing requires permission to change the company structure. The parameters are passed at the top level of the JSON.

| SDK method | REST method and parameters | Value in `bitrix24::Result` |
| --- | --- | --- |
| `get(&department::GetParams)` | [department.get](https://apidocs.bitrix24.com/api-reference/departments/department-get.html) takes `ID`, `NAME`, `PARENT`, `UF_HEAD`, `SORT`, `sort`, `order`, `start` | `department::GetResult` with `departments: Vec<Department>`, `next`, `total` |
| `fields()` | [department.fields](https://apidocs.bitrix24.com/api-reference/departments/department-fields.html) without parameters | `BTreeMap<String, String>` with field codes and names |
| `add(&department::AddParams)` | [department.add](https://apidocs.bitrix24.com/api-reference/departments/department-add.html) requires `NAME` and `PARENT`, and also takes `SORT` and `UF_HEAD` | Positive `Id` of the created department |
| `update(id, &department::UpdateParams)` | [department.update](https://apidocs.bitrix24.com/api-reference/departments/department-update.html) requires `ID`, takes changes to `NAME`, `PARENT`, `SORT`, `UF_HEAD` | `bool` |
| `delete(id)` | [department.delete](https://apidocs.bitrix24.com/api-reference/departments/department-delete.html) requires `ID` | `bool` |

To get the root department, pass `parent_id: Some(Id(0))`. For child departments, specify the parent ID. In `GetParams`, the `sort` field sets the sort key through `SortField`. The `sort_filter` field sends the numeric `SORT` filter. According to the documentation, the portal accepts this filter but does not apply it.

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::department::{GetParams, GetResult, SortField};
use bitrix24::typed::restv3::Direction;

async fn children(client: &Client, parent: Id, start: Option<u64>) -> Result<GetResult> {
    client.department().get(&GetParams {
        parent_id: Some(parent),
        sort: Some(SortField::Name),
        order: Some(Direction::Asc),
        start,
        ..Default::default()
    }).await
}
```

On update, `None` keeps the current value. To remove the head, pass `head_id: Some(Id(0))`. The write examples perform separate operations.

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::department::{AddParams, UpdateParams};

async fn create_team(client: &Client, parent: Id, head: Id) -> Result<Id> {
    client.department().add(&AddParams {
        head_id: Some(head),
        ..AddParams::new("Documentation", parent)
    }).await
}

async fn clear_head(client: &Client, team: Id) -> Result<bool> {
    client.department().update(team, &UpdateParams {
        head_id: Some(Id(0)),
        ..Default::default()
    }).await
}
```

## Pages, fields and retries

- `user.search` and `department.get` return [one page](https://apidocs.bitrix24.com/settings/how-to-call-rest-api/list-methods-pecularities.html) of up to 50 records. An empty array gives an empty vector. For the next page, repeat the request with the same conditions and pass `next` in `start`. In user search, the offset has the `i64` type. Use `i64::try_from` to convert it from `u64`.
- The SDK reads `next` and `total` from the outer response object. Both fields have the `Option<u64>` type. An absent `next` means the end of the list. A zero value stays `Some(0)`. For IDs and metadata, numbers and decimal strings are allowed. When sending, the SDK encodes an ID as a number.
- In `User` and `Department`, an omitted field or JSON `null` becomes `None`. The root usually has no `PARENT`. If there is no head, `UF_HEAD` can be absent or contain `"0"`, in which case `head_id` is `Some(Id(0))`. `raw` contains the original JSON of the row together with unknown fields. It can contain personal data.
- `user.admin`, `department.update` and `department.delete` read a boolean value directly from `result`, including `false`. The string `"true"` and numeric flags cause an error.
- Reads use `CallOptions::idempotent()`. `add`, `update` and `delete` follow `CallOptions::default()`. The client can retry a request on a top-level `QUERY_LIMIT_EXCEEDED` error within the attempt limit. After a dropped connection or HTTP 5xx without an error code, the client automatically retries only reads. Before you retry a write manually, check the state of the department.
