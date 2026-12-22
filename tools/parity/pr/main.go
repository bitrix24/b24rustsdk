// Synthetic data for a local comparison with the Rust example.
package main

import (
	"context"
	"fmt"
	b "github.com/bitrix24/b24gosdk"
	"github.com/bitrix24/b24gosdk/crm"
	"github.com/bitrix24/b24gosdk/restv3"
	"github.com/bitrix24/b24gosdk/tasks"
	"github.com/bitrix24/b24gosdk/user"
	"os"
	"strconv"
)

func emit(v any, err error) {
	if err != nil {
		if code, ok := b.CodeOf(err); ok {
			fmt.Println(code)
			return
		}
		fmt.Println("other_error")
		return
	}
	switch i := v.(type) {
	case *user.BasicProfile:
		fmt.Println(i.ID)
	case *user.User:
		fmt.Println(i.ID)
	case *user.GetResult:
		fmt.Println(i.Users[0].ID)
	case *crm.Deal:
		fmt.Println(i.ID)
	case *crm.Contact:
		fmt.Println(i.ID)
	case *crm.Company:
		fmt.Println(i.ID)
	case *tasks.Task:
		fmt.Println(i.ID)
	case []crm.Deal:
		fmt.Println(i[0].ID)
	case []crm.Contact:
		fmt.Println(i[0].ID)
	case []crm.Company:
		fmt.Println(i[0].ID)
	case []tasks.Task:
		fmt.Println(i[0].ID)
	case b.ID, bool:
		fmt.Println(v)
	default:
		panic("unexpected typed result")
	}
}
func main() {
	ctx := context.Background()
	if len(os.Args) != 2 {
		panic("expected a loopback port")
	}
	port, err := strconv.ParseUint(os.Args[1], 10, 16)
	if err != nil || port == 0 {
		panic("invalid loopback port")
	}
	host := fmt.Sprintf("http://127.0.0.1:%d", port)
	v1 := b.NewClient(host + "/rest/1/test/").Core()
	v3 := b.NewClient(host + "/rest/api/1/test/").Core()
	u, c, t := user.New(v1), crm.New(v3), tasks.New(v3)
	name, flag, zero := "check", false, b.ID(0)
	fields := tasks.TaskFields{FileIDs: []b.ID{}, NeedsControl: &flag, Extra: b.Params{"needsControl": true, "deadline": nil}}
	cols := []string{"id", "title"}
	order := restv3.Order{{Field: "title", Direction: restv3.Asc}, {Field: "id", Direction: restv3.Desc}}
	page := &restv3.Pagination{Page: 1, Limit: 10}
	filter := restv3.Filter{[]any{"id", ">", 1}}
	cf := crm.ContactFields{Name: &name, Opened: &flag, CompaniesID: []b.ID{}}
	co := crm.CompanyFields{Title: &name, Opened: &flag, ContactsID: []b.ID{}}
	emit(u.Profile(ctx))
	emit(u.Current(ctx))
	emit(u.Get(ctx, user.GetParams{Select: []string{"ID", "NAME"}, AdminMode: &flag}))
	emit(c.DealGet(ctx, crm.DealGetParams{ID: 42, Select: cols}))
	emit(c.DealList(ctx, crm.DealListParams{Select: cols, Order: order, Filter: filter, Pagination: page}))
	emit(c.DealAdd(ctx, crm.DealAddParams{Title: &name, CategoryID: &zero, Opened: &flag, Fields: b.Params{"title": "overridden"}}))
	emit(c.ContactGet(ctx, crm.ContactGetParams{ID: 42}))
	emit(c.ContactList(ctx, crm.ContactListParams{Select: []string{}}))
	emit(c.ContactAdd(ctx, cf))
	emit(c.ContactUpdate(ctx, crm.ContactUpdateParams{ID: 42, Fields: cf}))
	emit(c.CompanyGet(ctx, crm.CompanyGetParams{ID: 42}))
	emit(c.CompanyList(ctx, crm.CompanyListParams{Select: cols, Order: order, Filter: filter, Pagination: page}))
	emit(c.CompanyAdd(ctx, co))
	emit(c.CompanyUpdate(ctx, crm.CompanyUpdateParams{ID: 42, Fields: co}))
	emit(t.Get(ctx, tasks.GetParams{ID: 42, Select: cols}))
	emit(t.List(ctx, tasks.ListParams{Select: cols, Order: order, Filter: filter, Pagination: page}))
	emit(t.Add(ctx, tasks.AddParams{Title: name, CreatorID: 2, ResponsibleID: 3, Fields: fields}))
	emit(t.Update(ctx, tasks.UpdateParams{ID: 42, Title: &name, Fields: fields}))
}
