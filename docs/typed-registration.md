# Find and register a company by INN in REST 3.0

Enable the Cargo feature `typed` and use `client.crm().registration()`. The `crm` scope is required. A v1 client returns `Error::V1Unsupported` before sending a request.

| Method and official contract | When to call | Permissions on companies |
| --- | --- | --- |
| [`lookup(&params)`](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/requisites/crm-requisite-lookup-rest-v3.html) | View the directory data and the accessible matches without writing | View |
| [`company_add_by_inn(&params)`](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/requisites/crm-company-add-by-inn-rest-v3.html) | Find a company or create it together with a requisite and, if possible, a legal address | View, add and update |
| [`requisite_add_by_inn(company_id, &params)`](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/requisites/crm-company-requisite-add-by-inn-rest-v3.html) | Fill in a requisite of the selected company. The method is not available for contacts | Update this company |

## Check the data before writing

The lookup works only for Russia. Pass the INN (Russian taxpayer identification number) as a string to keep leading zeros. The SDK trims outer spaces and checks the format: 10 ASCII digits for an organization or 12 for an individual entrepreneur. The SDK does not verify the checksum. The INN in the example is fictitious.

```rust
use bitrix24::{Client, Id, Result};
use bitrix24::typed::crm::registration::{InnParams, LookupItem};

async fn preview(client: &Client, params: &InnParams) -> Result<LookupItem> {
    client.crm().registration().lookup(params).await
}

let mut params = InnParams::new("0000000001");
assert_eq!(params.preset_id, None);
params.preset_id = Some(Id(4));
assert_eq!(params.inn, "0000000001");
```

All parameters are passed at the JSON root. `inn` is required, and adding a requisite also requires a positive `companyId`. The optional `presetId` must be positive. In `extra` you can pass additional parameters, including `null`. The keys `inn`, `presetId`, `companyId`, `fields` and `auth` are reserved. Violating these conditions gives `Error::Params` before any HTTP request.

If you omit `preset_id`, the portal uses the default company preset. To query the directory, the preset must be enabled and belong to Russia. The portal checks the country, whether the preset is available, and the Bitrix24 subscription plan. For another country, the error `DIRECTORY_COUNTRY_NOT_SUPPORTED` is possible. The directory can choose another preset by the type of organization. See the actual `LookupItem.preset_id`.

In `result.item`, the name `title`, `presetId`, the `requisite` object, the `address` field and the `existingCompaniesId` array are required. Inside `requisite`, the directory returns only the populated fields of the selected preset. If a key is omitted, the corresponding field gets `None`. An explicit `null` in a known field, for example `inn`, `presetId` or `directorName`, gives `Error::Protocol`. Additional fields are kept in `requisite.raw`, including `null`.

A legal address has `typeId = 6`, unpopulated strings arrive empty. If there is no address, the portal returns `address: null`. If the key itself is missing, the result is `Error::Protocol`.

`existing_companies_id` contains only visible companies in ascending ID order. An empty list does not rule out a hidden match. In that case, an attempt to create the company can return `COMPANY_EXISTS_NOT_ACCESSIBLE`.

## Choose one write operation

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::crm::registration::{InnParams, RegistrationResult};

async fn register(client: &Client, params: &InnParams, company: Option<Id>)
    -> Result<RegistrationResult>
{
    let api = client.crm().registration();
    match company {
        Some(id) => api.requisite_add_by_inn(id, params).await,
        None => api.company_add_by_inn(params).await,
    }
}
```

Both methods read `result` directly. The fields `id`, `requisiteId`, `created` and `addressCreated` are required.

- When registering a company, `id` refers to the company, and `requisite_id` contains the requisite ID. If there are several matches, the portal returns the accessible company with the lowest ID. In this case it skips the preset check and the directory query, and both flags are `false`.
- When adding a requisite, `id` refers to the requisite, and `requisiteId` is always `null` (`None`). The portal checks for matches only in the specified company. It can add an address to the existing requisite, in which case `created == false` and `address_created == true`.

After HTTP 502 without a REST code, the client can retry the lookup under its retry policy. In this case, both writes require a check of the saved data before a manual retry.

With `PARTIALLY_APPLIED`, some of the changes are already saved. The function `bitrix24::typed::crm::registration::partial_company_id(&error)` reads the company ID from `error.details.companyId`. If the ID is missing or invalid, the function returns `None`. Check the company and the requisite. If necessary, call `requisite_add_by_inn` with this ID and the same INN. The SDK does not automatically execute the command from `completeWith`.

The original JSON is available in `raw` of the result, the requisite and the address. The portal can return personal data in an error. Do not log the INN, the contents of `raw` or `ApiError.raw_body`.
