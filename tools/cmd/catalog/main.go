// Command catalog checks, renders, tests and packages the catalog.
//
//	catalog list -tier full [-distributions <names>] [-ids <ids>]  e2e CI matrix as JSON; full without IDs lists what is stale
//	catalog e2e -tier full [-distribution kind|k3s|rke2|kubesolo] [-nodes 1|3] [-cluster current] [ids]  run a test tier (see tier.go)
//	catalog budget                      memory budget of config/budget.yaml
//	catalog merge [-keep <dir>] <dir>   merge measurements uploaded by CI jobs into measurements/
package main

import (
	"encoding/json"
	"flag"
	"fmt"
	"log/slog"
	"os"
	"path/filepath"
	"slices"
	"strings"

	"github.com/zeabur-oss/catalog/tools/internal/catalog"
	"github.com/zeabur-oss/catalog/tools/internal/templates"
)

// repo is everything under components/ and templates/.
type repo struct {
	cat       *catalog.Catalog
	templates []*templates.Template
}

var commands = map[string]func(*flag.FlagSet, *repo) error{
	"list":   list,
	"e2e":    e2e,
	"budget": budget,
	"merge":  merge,
}

func main() {
	if len(os.Args) < 2 || commands[os.Args[1]] == nil {
		fmt.Fprintln(os.Stderr, "usage: catalog list|e2e|budget|merge [flags] [ids]")
		os.Exit(2)
	}
	if dir, err := os.UserCacheDir(); err == nil {
		catalog.CacheDir = filepath.Join(dir, "catalog")
	}
	// Isolate helm from the user's repositories and registry logins.
	helm := filepath.Join(catalog.CacheDir, "helm")
	os.Setenv("HELM_REPOSITORY_CONFIG", filepath.Join(helm, "repositories.yaml"))
	os.Setenv("HELM_REPOSITORY_CACHE", filepath.Join(helm, "repository"))
	os.Setenv("HELM_REGISTRY_CONFIG", filepath.Join(helm, "registry.json"))

	name := os.Args[1]
	fs := flag.NewFlagSet(name, flag.ExitOnError)
	r := &repo{}
	var err error
	r.cat, err = catalog.Load(".")
	if err == nil {
		r.templates, err = templates.Load(".")
	}
	if err == nil {
		err = deriveServices(r.templates)
	}
	if err == nil {
		err = commands[name](fs, r)
	}
	if err != nil {
		slog.Error("catalog "+name+" failed", "err", err)
		os.Exit(1)
	}
}

// list prints the full CI matrix for stale or named subjects.
func list(fs *flag.FlagSet, r *repo) error {
	tier := fs.String("tier", "full", "full measurement tier")
	only := fs.String("distributions", "", "full: only these distributions, separated by commas; kind runs with 1 and 3 nodes")
	idList := fs.String("ids", "", "only these component or template IDs, separated by commas")
	fs.Parse(os.Args[2:])
	targets := fullTargets()
	if *only != "" {
		names := strings.Split(*only, ",")
		for _, d := range names {
			if !slices.Contains(fullDistributions(), d) {
				return fmt.Errorf("unknown distribution %q; use %s", d, strings.Join(fullDistributions(), ", "))
			}
		}
		targets = slices.DeleteFunc(targets, func(t target) bool { return !slices.Contains(names, t.distribution) })
	}
	ids := splitIDs(*idList)
	type job struct {
		Distribution string `json:"distribution,omitempty"`
		Nodes        int    `json:"nodes,omitempty"`
		Arch         string `json:"arch,omitempty"`
		Component    string `json:"component,omitempty"`
		Template     string `json:"template,omitempty"`
	}
	jobs := []job{}
	if *tier != "full" {
		return fmt.Errorf("unknown -tier %q; use full", *tier)
	}
	for _, tg := range targets {
		for _, arch := range []string{"amd64", "arm64"} {
			selected, err := choose(r, ids, tg, arch)
			if err != nil {
				return err
			}
			all, err := subjects(r, tg, selected)
			if err != nil {
				return err
			}
			subs, skip, err := onArch(all, arch)
			if err != nil {
				return err
			}
			for _, id := range skip {
				slog.Info("skipped", "id", id, "target", tg.String(), "arch", arch, "status", skipped(arch))
			}
			for _, s := range subs {
				dir, path := s.Measurement(arch)
				switch {
				case path == "":
				case dir == componentsDir:
					jobs = append(jobs, job{Distribution: tg.distribution, Nodes: tg.nodes, Arch: arch, Component: s.ID()})
				default:
					jobs = append(jobs, job{Distribution: tg.distribution, Nodes: tg.nodes, Arch: arch, Template: s.ID()})
				}
			}
		}
	}
	return json.NewEncoder(os.Stdout).Encode(map[string]any{"include": jobs})
}

// config is config/kubernetes.yaml.
type config struct {
	Versions []string `yaml:"versions"`
	E2E      struct {
		Version string `yaml:"version"` // kindest/node
	} `yaml:"e2e"`
	K3s            k3sConfig            `yaml:"k3s"`
	RKE2           rke2Config           `yaml:"rke2"`
	Kubesolo       kubesoloConfig       `yaml:"kubesolo"`
	HelmController helmControllerConfig `yaml:"helmController"`
}

func loadConfig() (config, error) {
	var cfg config
	return cfg, catalog.ReadYAML("config/kubernetes.yaml", &cfg)
}

func selectComponents(cat *catalog.Catalog, ids []string) ([]*catalog.Component, error) {
	if len(ids) == 0 {
		return cat.Components, nil
	}
	var out []*catalog.Component
	for _, id := range ids {
		c, ok := cat.Get(id)
		if !ok {
			return nil, fmt.Errorf("unknown component %q", id)
		}
		out = append(out, c)
	}
	return out, nil
}
