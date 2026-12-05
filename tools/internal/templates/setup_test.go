package templates_test

import (
	"encoding/json"
	"slices"
	"testing"

	templates "github.com/zeabur-oss/catalog/tools/internal/templates"
)

func TestSplitSetupHoldsBackTheGates(t *testing.T) {
	manifest := []byte(`apiVersion: batch/v1
kind: Job
metadata: {name: setup}
---
apiVersion: networking.k8s.io/v1
kind: Ingress
metadata: {name: app}
---
apiVersion: v1
kind: Service
metadata: {name: app}
`)
	names := func(t *testing.T, list []byte) []string {
		t.Helper()
		if list == nil {
			return nil
		}
		var l struct {
			Items []struct {
				Kind string `json:"kind"`
			} `json:"items"`
		}
		if err := json.Unmarshal(list, &l); err != nil {
			t.Fatal(err)
		}
		var kinds []string
		for _, i := range l.Items {
			kinds = append(kinds, i.Kind)
		}
		return kinds
	}
	r := &templates.Template{Setup: &templates.Setup{Job: "setup", Gates: []templates.ObjectRef{
		{APIVersion: "networking.k8s.io/v1", Kind: "Ingress", Name: "app"},
	}}}
	first, gated, err := templates.SplitSetup(r, manifest)
	if err != nil {
		t.Fatal(err)
	}
	if got := names(t, first); !slices.Equal(got, []string{"Job", "Service"}) {
		t.Errorf("first: got %v", got)
	}
	if got := names(t, gated); !slices.Equal(got, []string{"Ingress"}) {
		t.Errorf("gated: got %v", got)
	}
	first, gated, err = templates.SplitSetup(&templates.Template{}, manifest)
	if err != nil {
		t.Fatal(err)
	}
	if got := names(t, first); len(got) != 3 || gated != nil {
		t.Errorf("without a setup: got %v and %s", got, gated)
	}
	if got := (templates.ObjectRef{APIVersion: "networking.k8s.io/v1", Kind: "Ingress"}).Resource(); got != "ingress.networking.k8s.io" {
		t.Errorf("resource: got %s", got)
	}
}
