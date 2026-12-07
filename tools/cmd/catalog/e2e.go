package main

import (
	"encoding/json"
	"flag"
	"fmt"
	"os"
	"path/filepath"

	"github.com/zeabur-oss/catalog/tools/internal/catalog"
)

func e2e(fs *flag.FlagSet, r *repo) error {
	tier := fs.String("tier", "full", "full measurement tier")
	cluster := fs.String("cluster", "kind", "kind creates a cluster for each test; current uses KUBECONFIG")
	distribution := fs.String("distribution", kindDistribution, "full: kind, or k3s, rke2 or kubesolo (installed on this host)")
	nodes := fs.Int("nodes", 1, "full: nodes of the cluster: 1 or 3 on kind, 1 on a host distribution")
	write := fs.Bool("write", false, "full: update measurements/ for passing tests")
	keep := fs.Bool("keep", false, "keep the clusters")
	fs.Parse(os.Args[2:])
	if *cluster != "kind" && *cluster != "current" {
		return fmt.Errorf("unknown -cluster %q; use kind or current", *cluster)
	}
	if *tier != "full" {
		return fmt.Errorf("unknown -tier %q; use full", *tier)
	}
	cfg, err := loadConfig()
	if err != nil {
		return err
	}
	return runFull(r, cfg, tierOptions{target: target{*distribution, *nodes}, ids: fs.Args(),
		write: *write, keep: *keep, current: *cluster == "current"})
}

// newTester supplies input values for the full tier.
func newTester(r *repo) *catalog.Tester {
	return &catalog.Tester{Catalog: r.cat, Overrides: fullOverrides, Unready: fullUnready, Fixtures: fullComponentValues}
}

func writeJSON(path string, v any) error {
	data, err := json.MarshalIndent(v, "", "  ")
	if err != nil {
		return err
	}
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		return err
	}
	return os.WriteFile(path, append(data, '\n'), 0o644)
}
