package catalog

import (
	"reflect"
	"regexp"
	"testing"
)

func TestValues(t *testing.T) {
	c := &Component{
		ID: "x/y",
		Releases: []Release{{
			Name:  "r",
			Type:  "helm",
			Chart: "oci://example/r",
			Values: `
a: {b: 1, c: [3]}
list: [{name: first}]`,
		}},
	}
	got, err := c.values(c.Releases[0])
	if err != nil {
		t.Fatal(err)
	}
	want := map[string]any{
		"a":    map[string]any{"b": 1, "c": []any{3}},
		"list": []any{map[string]any{"name": "first"}},
	}
	if !reflect.DeepEqual(got, want) {
		t.Errorf("got %v, want %v", got, want)
	}
}

func TestInstallOrder(t *testing.T) {
	cat := &Catalog{Components: []*Component{
		{ID: "x", Provides: &Provides{Capability: "a"}, Requires: []Ref{{Capability: "b"}}},
		{ID: "y", Provides: &Provides{Capability: "b"}},
		{ID: "z", Provides: &Provides{Capability: "b"}},
	}}
	order, err := cat.InstallOrder(ByID("x"))
	if err != nil || len(order) != 2 || order[0].ID != "y" {
		t.Fatalf("got %v, %v", order, err)
	}
	if _, err := cat.InstallOrder([]Ref{{Component: "b"}}); err == nil {
		t.Error("a component ref resolved a capability")
	}
	cat.Components[1].Requires = []Ref{{Component: "x"}}
	if _, err := cat.InstallOrder(ByID("x")); err == nil {
		t.Error("cycle not detected")
	}
}

func TestRandom(t *testing.T) {
	for _, c := range []struct {
		in   Generate
		want string
	}{
		{Generate{Type: GenerateRandom, Bytes: 64, Encoding: "hex"}, "^[0-9a-f]{128}$"},
		{Generate{Type: GenerateRandom, Bytes: 24, Encoding: "base64url"}, "^[A-Za-z0-9_-]{32}$"},
	} {
		if v := c.in.Random(); !regexp.MustCompile(c.want).MatchString(v) {
			t.Errorf("%+v: %q does not match %s", c.in, v, c.want)
		}
	}
}
