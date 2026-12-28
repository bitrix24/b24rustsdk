# Typed methods of Bitrix24 Rust SDK 0.1

Enable the `typed` Cargo feature on the `bitrix24` dependency. In a local working copy of the SDK, you can run the checks with `cargo test --locked --features typed`.

With `typed`, 203 methods are available, 115 of them for REST v1 and 88 for REST v3. Add `oauth` or `app` to open 13 more REST v1 application methods: event subscriptions, options and placements. To check all groups, run `cargo test --locked --features typed,oauth`.

All 216 REST methods use the existing `bitrix24::Client`, its authorization, transport and attempt limit. All parameter and response types are in `bitrix24::typed`. The base URL determines the REST version. If it does not match, the call ends before any HTTP request with `Error::V3Unsupported` for v1 groups on v3 or `Error::V1Unsupported` for v3 groups on v1.

## Example

The function takes two clients that are already configured. It reads the current user through v1 and requests the first page of that user's deals through v3. Both clients must access the same portal. For an application, create them from [one OAuth session](oauth-v3.md).

```no_run
use bitrix24::{Client, Result};
use bitrix24::typed::crm::Deal;
use bitrix24::typed::restv3::{ListParams, Order, Pagination, Sort};

async fn my_deals(v1: &Client, v3: &Client) -> Result<Vec<Deal>> {
    let user = v1.user().current().await?;
    let id = user.id.ok_or(bitrix24::Error::Protocol("missing user ID"))?;
    v3.crm().deal_list(&ListParams {
        select: Some(vec!["id".into(), "title".into()]),
        filter: Some(vec![serde_json::json!(["assignedById", "=", id])]),
        order: Order(vec![Sort::asc("title"), Sort::desc("id")]),
        pagination: Some(Pagination {
            page: Some(1),
            limit: Some(20),
            ..Default::default()
        }),
    }).await
}
```

The example uses `serde_json` for the filter. IDs of type `bitrix24::Id` accept a number or a numeric string in responses. When sending, the SDK encodes the ID as a number.

## Methods and results

All calls are asynchronous. The tables show the type of the successful value inside `bitrix24::Result`.

### Users, REST v1

Use `client.user()` and the types from `bitrix24::typed::user` with a URL of the form `/rest/…/`.

| Method | REST | Result |
| --- | --- | --- |
| `profile()` | `profile` | `Option<BasicProfile>`, an empty array for an inactive user gives `None` |
| `current()` | `user.current` | `User` |
| `get(&GetParams)` | `user.get` | `GetResult` with `users: Vec<User>`, `next` and `total` |
| `search(&SearchParams)` | `user.search` | `GetResult` |
| `fields()` | `user.fields` | `BTreeMap<String, String>` |
| `admin()` | `user.admin` | `bool` |

`user::GetParams` provides `filter`, `select`, `sort`, `order`, `admin_mode`, `image_resize` and `start`. Set the direction with `restv3::Direction` and the photo size with `user::ImageResize`. For the next page, use the offset from `next`. The value `start: Some(-1)` requests a page without counting the total.

### Departments, CRM and application events, REST v1

| Group | REST | Examples, parameter and response types |
| --- | --- | --- |
| `client.department()` | `department.get`, `fields`, `add`, `update`, `delete` | [Departments and user search](typed-directory.md) |
| `client.items()` | `crm.item.get`, `list`, `fields`, `add`, `update`, `delete` | [CRM and smart process items](typed-items.md) |
| `client.currencies()` | `crm.currency.fields`, `list`, `get`, `add`, `update`, `delete`, `base.get`, `base.set` | [CRM currencies](typed-currencies.md) |
| `client.currency_localizations()` | `crm.currency.localizations.fields`, `get`, `set`, `delete` | [Currency localizations](typed-currency-localizations.md) |
| `client.product_rows()` | `crm.item.productrow.fields`, `get`, `list`, `getAvailableForPayment`, `add`, `update`, `delete`, `set` | [CRM product rows](typed-product-rows.md) |
| `client.crm_types()` | `crm.type.list`, `get`, `getByEntityTypeId`, `fields`, `add`, `update`, `delete` | [Smart process settings](typed-crm-types.md) |
| `client.categories()` | `crm.category.list`, `get`, `fields`, `add`, `update`, `delete` | [CRM categories (pipelines)](typed-categories.md) |
| `client.templates()` | `crm.documentgenerator.template.get`, `list`, `getfields`, `add`, `update`, `delete` | [Document templates](typed-templates.md). The `fields` call corresponds to `getfields` |
| `client.numerators()` | `crm.documentgenerator.numerator.get`, `list`, `add`, `update`, `delete` | [Document numerators](typed-numerators.md) |
| `client.statuses()` | `crm.status.get`, `list`, `fields`, `entity.types`, `entity.items`, `add`, `update`, `delete` | [CRM dictionaries and stages](typed-statuses.md) |
| `client.bank_details()` | `crm.requisite.bankdetail.fields`, `get`, `list`, `add`, `update`, `delete` | [Bank details](typed-bank-details.md). An account has its own ID |
| `client.addresses()` | `crm.address.fields`, `list`, `add`, `update`, `delete`, `crm.enum.addresstype` | [Addresses](typed-addresses.md). The key consists of the address type, the owner type and the owner ID |
| `client.requisites()` | `crm.requisite.fields`, `get`, `list`, `add`, `update`, `delete` | [CRM requisites](typed-requisites.md) for v1 compatibility |
| `client.requisite_links()` | `crm.requisite.link.fields`, `get`, `list`, `register`, `unregister` | [Links to CRM objects](typed-requisite-links.md). The key includes the object type and ID |
| `client.requisite_presets()` | `crm.requisite.preset.fields`, `get`, `list`, `countries`, `add`, `update`, `delete` | [Requisite presets](typed-requisite-presets-v1.md) and the country directory |
| `client.preset_fields()` | `crm.requisite.preset.field.fields`, `availabletoadd`, `get`, `list`, `add`, `update`, `delete` | [Preset fields](typed-preset-fields.md). In Rust, `available_to_add` returns the list of available codes |
| `client.requisite_userfields()` | `crm.requisite.userfield.get`, `list`, `add`, `update`, `delete` | [Requisite user fields](typed-requisite-userfields.md). Changing a field definition affects the CRM schema |
| `client.application()` | `app.info`, `scope`, `method.get`, `feature.get` | [Application and portal info](typed-app.md), webhook or OAuth |
| `client.events()` | `events`, `event.get`, `event.bind`, `event.unbind`, `event.test` | [Application subscriptions](typed-events.md), OAuth only |
| `client.options()` | `app.option.get`, `app.option.set`, `user.option.get`, `user.option.set` | [Application and user options](typed-app.md#application-and-user-options), OAuth only |
| `client.placements()` | `placement.list`, `get`, `bind`, `unbind` | [Placements](typed-app.md#placements), OAuth only |

For `crm.item.*`, specify `EntityTypeId`. The add and update methods return the saved `Item`. For departments, the add method returns a positive `Id`, and update and delete return `bool`.

With the additional `multipart` feature, you can add and update templates with `add_multipart` and `update_multipart`. Both variants call the same REST methods as JSON and are counted once in the catalog. When reading numerators, use `next_start` from the `list` result, because the server does not return the usual `next` cursor.

### CRM and tasks, REST v3

Use a URL of the form `/rest/api/…/`. Read parameters are shared by deals, contacts, companies, leads and tasks and are in `bitrix24::typed::restv3`. CRM methods are available through `client.crm()`, task methods through `client.tasks()`. Lead types are in `crm::leads`, other CRM records in `crm`, tasks and results in `tasks`. See [CRM write operations](typed-crm-writes.md), [leads](typed-leads.md), [task results](typed-task-actions.md) and the [comparison with the Go SDK](go-parity.md).

| Method | REST | Result |
| --- | --- | --- |
| `deal_get(&GetParams)` | `crm.deal.get` | `Deal` |
| `deal_list(&ListParams)` | `crm.deal.list` | `Vec<Deal>` |
| `deal_add(&DealFields)` | `crm.deal.add` | `Id` |
| `deal_update(id, &DealFields)` | `crm.deal.update` | `bool` |
| `deal_delete(id)` | `crm.deal.delete` | `bool` |
| `contact_get(&GetParams)` | `crm.contact.get` | `Contact` |
| `contact_list(&ListParams)` | `crm.contact.list` | `Vec<Contact>` |
| `contact_add(&ContactFields)` | `crm.contact.add` | `Id` |
| `contact_update(id, &ContactFields)` | `crm.contact.update` | `bool` |
| `contact_delete(id)` | `crm.contact.delete` | `bool` |
| `company_get(&GetParams)` | `crm.company.get` | `Company` |
| `company_list(&ListParams)` | `crm.company.list` | `Vec<Company>` |
| `company_add(&CompanyFields)` | `crm.company.add` | `Id` |
| `company_update(id, &CompanyFields)` | `crm.company.update` | `bool` |
| `company_delete(id)` | `crm.company.delete` | `bool` |
| `lead_get(&GetParams)` | `crm.lead.get` | `Lead` |
| `lead_list(&ListParams)` | `crm.lead.list` | `Vec<Lead>` |
| `lead_add(&LeadFields)` | `crm.lead.add` | `Id` |
| `lead_update(id, &LeadFields)` | `crm.lead.update` | `bool` |
| `lead_delete(id)` | `crm.lead.delete` | `bool` |
| `get(&GetParams)` | `tasks.task.get` | `Task` |
| `list(&ListParams)` | `tasks.task.list` | `Vec<Task>` |
| `add(&tasks::AddParams)` | `tasks.task.add` | `Task` |
| `update(id, &tasks::UpdateParams)` | `tasks.task.update` | `bool` |
| `delete(id)` | `tasks.task.delete` | `bool` |
| `result_list(task_id, &ListParams)` | `tasks.task.result.list` | `Vec<TaskResult>` |
| `result_add(task_id, text)` | `tasks.task.result.add` | `TaskResult` |
| `result_add_from_chat_message(message_id)` | `tasks.task.result.addfromchatmessage` | `TaskResult` |
| `result_update(id, text)` | `tasks.task.result.update` | `TaskResult` |
| `result_delete(id)` | `tasks.task.result.delete` | `bool` |

- `GetParams::new(id)` leaves the choice of fields to the portal. For a deal, company, contact and task, such a read requires an ID in the response. The returned ID must match the requested one even with a narrow projection, otherwise the client returns `Error::Protocol`. For an explicit `select`, include `"id"` as well if you need it. `Some(vec![])` sends an empty field list. In this case CRM may return an empty array instead of the record object.
- `ListParams` sets `select`, the `Filter` array of conditions, the `Order` and the `Pagination`. One call returns one page from `result.items`. Use a `page` number starting from 1 or an `offset` together with `limit`.
- `Order` serializes keys in priority order. A repeated field name causes an error before sending. Typed lists are serialized directly. In v1 pagination and batch, the SDK preserves the key order supplied by the serializer.
- Record fields have the type `Option<T>`. Both a missing field and JSON `null` give `None`. The full original JSON is available in `raw` of type `Box<RawValue>`, including user fields and related objects. To read a single field, you can call `bitrix24::unwrap_key(&deal.raw, "UF_CRM_123")`. Data from `raw` may contain personal information.

### CRM object addresses, REST v3

| Service | Methods | Record selection |
| --- | --- | --- |
| [`client.crm().addresses(owner)`](typed-owner-addresses.md) | `get`, `list`, `add`, `update`, `delete` | Separate routes for a company and a contact. To work by requisite ID, see [requisite addresses](typed-requisite-addresses.md) |
| [`client.crm().lead_addresses()`](typed-lead-addresses.md) | `get`, `set`, `delete` | A lead has one address. The key is the lead ID |
| [`client.crm().address_list(…)`](typed-lead-addresses.md) | `crm.address.list` | General address list in v3. The [v1 method](typed-addresses.md) with the same name has a different contract |

### Company and contact requisites, REST v3

Choose `Owner::Company` or `Owner::Contact` from `bitrix24::typed::crm::requisites` and call `client.crm().requisites(owner)`. The owner type selects the `company` or `contact` segment in the method name. Each of the 17 functions covers two different REST methods. For new integrations, refer to the [REST 3.0 reference](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/requisites/index.html).

| Data | Functions | Which IDs to use |
| --- | --- | --- |
| [Requisites](typed-owner-requisites.md) | `get`, `list`, `add`, `update`, `delete` | List and create need the owner ID. Other operations take the requisite ID |
| [Bank details](typed-bank-requisites.md) | `bank_get`, `bank_list`, `bank_add`, `bank_update`, `bank_delete` | List and create need the requisite ID. Other operations take the bank details ID |
| [Addresses](typed-requisite-addresses.md) | `address_get`, `address_list`, `address_add`, `address_update`, `address_delete` | The list is requested by requisite ID. The key of a single address consists of `requisiteId` and `typeId` |
| [Presets](typed-requisite-presets.md) | `preset_get`, `preset_list` | Get by preset ID, or list active presets without pagination |

The lists of the first three groups have `limit` and `offset`. Leave `page` empty. All operations are checked against local responses. The [live check in RU](acceptance.md#crm-ru-wave7) covered writing company and contact requisites, matching company bank details and addresses between REST versions, and selecting requisites in a deal.

### Requisite lookup and selection, REST v3

| Service | Functions | Purpose |
| --- | --- | --- |
| [`client.crm().registration()`](typed-registration.md) | `lookup`, `company_add_by_inn`, `requisite_add_by_inn` | Lookup by Russian INN, company registration or adding a requisite. If a company was created partially, check `partial_company_id` |
| [`client.crm().requisite_directory()`](typed-requisite-directory.md) | `list`, `company_banks`, `contact_banks` | General list of requisites, and bank details by owner ID. The `crm.requisite.list` call is also available in REST v1 through `client.requisites()`, the request formats differ |
| [`client.crm().selection()`](typed-requisite-selection.md) | `deal_client_get`, `deal_client_set`, `deal_company_get`, `deal_company_set` | Read, replace or clear the client's and seller's requisites in a deal |

## Writes and retries

In `DealFields`, `ContactFields`, `CompanyFields`, `LeadFields` and `TaskFields`, a `None` value omits the field. Explicit `false`, zero, an empty string and an empty vector are sent. For contacts and companies, supplied lists replace the previous values, and an empty list clears them. For phones, email, websites and messengers, use `FieldValueInput` for writes and `FieldValue` for reads. Pass additional fields and an explicit JSON `null` in `extra`. If names match, the typed value takes precedence.

To create a task, set `title`, `creator_id`, `responsible_id` and `fields: TaskFields`. An update takes the task ID separately and `UpdateParams` with optional `title`, `responsible_id` and a set of `fields`. On creation, the SDK checks for a positive ID in `result.item.id` for a task and in `result.id` for CRM. Updating a CRM record or the task itself and all six delete methods read a strictly boolean `result.result`, including `false`. Adding and updating a task result returns `TaskResult` from `result.item`.

Reads use `CallOptions::idempotent()`. Writes use `CallOptions::default()`. The client can retry them on a top-level `QUERY_LIMIT_EXCEEDED`. After a dropped connection or a 5xx response without a code, the SDK does not automatically retry a write. Before a manual retry, check whether the portal has already applied the changes.
