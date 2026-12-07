package main

import (
	"cmp"
	"errors"
	"fmt"
	"log/slog"
	"runtime"
	"slices"
	"strings"
	"time"

	"github.com/zeabur-oss/catalog/tools/internal/catalog"
	"github.com/zeabur-oss/catalog/tools/internal/templates"
)

// target is where a full run installs: kind with 1 or 3 nodes, or a
// distribution on this host, which is 1 node. Every target installs the same
// values.
type target struct {
	distribution string
	nodes        int
}

func (t target) String() string {
	if t.nodes == 1 {
		return t.distribution + " with 1 node"
	}
	return fmt.Sprintf("%s with %d nodes", t.distribution, t.nodes)
}

// host reports whether t installs a distribution on this host.
func (t target) host() bool { return t.distribution != kindDistribution }

// fullTargets returns kind with 1 and 3 nodes, then each distribution on this
// host.
func fullTargets() []target {
	out := []target{{kindDistribution, 1}, {kindDistribution, 3}}
	for _, d := range hostDistributions {
		out = append(out, target{d, 1})
	}
	return out
}

// fullDistributions returns kind, then each distribution on this host.
func fullDistributions() []string {
	return append([]string{kindDistribution}, hostDistributions...)
}

// row is one line of the tier report.
type row struct {
	subject string
	status  string
	timings catalog.Timings
	err     error
}

func report(title string, rows []row) error {
	fmt.Printf("\n%s:\n", title)
	var errs []error
	var total time.Duration
	for _, r := range rows {
		status := cmp.Or(r.status, "PASS")
		if r.err != nil {
			status = "FAIL " + r.err.Error()
			errs = append(errs, fmt.Errorf("%s: %w", r.subject, r.err))
		}
		var took time.Duration
		for _, p := range r.timings {
			took += p.Took
		}
		total += took
		fmt.Printf("  %-48s %s\n  %-48s %s (total %s)\n", r.subject, status, "", r.timings, took)
	}
	fmt.Printf("  total %s\n", total)
	return errors.Join(errs...)
}

// onArch splits subs into those that run on arch and the IDs of the others.
func onArch(subs []candidate, arch string) ([]candidate, []string, error) {
	var on []candidate
	var off []string
	for _, s := range subs {
		ok, err := runsOn(s, arch)
		if err != nil {
			return nil, nil, err
		}
		if ok {
			on = append(on, s)
		} else {
			off = append(off, s.ID())
		}
	}
	return on, off, nil
}

// templateRefs returns the requirements of a template and its S3 store.
func templateRefs(t *templates.Template) []catalog.Ref {
	refs := slices.Clone(t.Requires)
	if fullTemplateValues[t.ID].S3 {
		refs = append(refs, catalog.Ref{Component: templates.S3Component})
	}
	return refs
}

// candidate is a subject that a run may test.
type candidate struct {
	subject
	order []*catalog.Component // what the test installs, in order
}

// subjects returns what p selects on tg: every component, or on a host only
// the components whose distributions allow it, and on templateTarget every
// template.
func subjects(r *repo, tg target, p pick) ([]candidate, error) {
	var out []candidate
	for _, c := range r.cat.Components {
		if tg.host() && !hostRuns(tg.distribution, c) {
			continue
		}
		order, err := r.cat.InstallOrder(catalog.ByID(c.ID))
		if err != nil {
			return nil, err
		}
		if p.has(c.ID, order) {
			out = append(out, candidate{componentSubject{r, c}, order})
		}
	}
	if tg != templateTarget {
		return out, nil
	}
	for _, t := range r.templates {
		sub := templateSubject{r, t}
		order, err := sub.Order()
		if err != nil {
			return nil, err
		}
		if p.has(t.ID, order) {
			out = append(out, candidate{sub, order})
		}
	}
	return out, nil
}

// kubesoloDistribution is the distribution KubeSolo.
const kubesoloDistribution = "kubesolo"

// installOrder returns what testing id installs.
func installOrder(r *repo, id string) ([]*catalog.Component, error) {
	s, ok := r.subjectOf(id)
	if !ok {
		return nil, fmt.Errorf("unknown component or template %q", id)
	}
	return s.Order()
}

type tierOptions struct {
	target      target
	ids         []string
	write, keep bool
	current     bool // test on the cluster that KUBECONFIG names instead of kind
}

// runTemplate runs a template's e2e and records the time after its
// dependencies as the template phase. It returns the template idle usage.
func runTemplate(r *repo, t *catalog.Tester, id string) ([]catalog.PodUsage, error) {
	slog.Info("testing", "template", id)
	tmpl, err := templates.Get(r.templates, id)
	if err != nil {
		return nil, err
	}
	values := e2eValues(tmpl)
	start := time.Now()
	usage, err := templates.E2E(t, tmpl, values)
	took := time.Since(start)
	for _, p := range t.Timings {
		took -= p.Took
	}
	t.Timings = append(t.Timings, catalog.Phase{Name: "template", Took: took.Round(time.Second)})
	return usage, err
}

// runFull tests each component and template in a fresh cluster with the full
// checks.
func runFull(r *repo, cfg config, o tierOptions) error {
	if !slices.Contains(fullTargets(), o.target) {
		return fmt.Errorf("unknown target %s; use kind with -nodes 1 or 3, or %s with -nodes 1",
			o.target, strings.Join(hostDistributions, ", "))
	}
	p, err := choose(r, o.ids, o.target, runtime.GOARCH)
	if err != nil {
		return err
	}
	subs, err := subjects(r, o.target, p)
	if err != nil {
		return err
	}
	for _, id := range o.ids {
		if !slices.ContainsFunc(subs, func(s candidate) bool { return s.ID() == id }) {
			return fmt.Errorf("%s is not tested on %s", id, o.target)
		}
	}
	subs, skip, err := onArch(subs, runtime.GOARCH)
	if err != nil {
		return err
	}
	var rows []row
	for _, id := range skip {
		rows = append(rows, row{subject: id, status: skipped(runtime.GOARCH)})
	}
	t := newTester(r)
	for _, s := range subs {
		t.Timings = nil
		in, err := inputs(r, cfg, s.ID(), o.target, runtime.GOARCH)
		if err != nil {
			return err
		}
		var c *cluster
		var setupErr error
		if !o.current {
			start := time.Now()
			if o.target.host() {
				c, err = createHost(cfg, o.target.distribution, fullNodeSetup, s.order)
			} else {
				c, err = createCluster(o.target.nodes, cfg.E2E.Version, fullNodeSetup, s.order)
			}
			t.Timings.Since("cluster", start)
			setupErr = err
		}
		rw := row{subject: s.ID()}
		rw.status, rw.err = s.Run(t, runSpec{cfg: cfg, target: o.target, in: in, write: o.write, setupErr: setupErr})
		rw.timings = t.Timings
		rows = append(rows, rw)
		if c != nil && !o.keep {
			c.delete()
		}
	}
	return report("full on "+o.target.String(), rows)
}

// currentEnvironment returns the environment of the current cluster.
func currentEnvironment(cfg config, tg target) (Environment, error) {
	out, err := catalog.Run(nil, "kubectl", "version", "-o", "json")
	if err != nil {
		return Environment{}, err
	}
	return environmentOf(cfg, tg, out)
}

// podSummary is the status of a measured test: the workloads it measured.
func podSummary(pods []catalog.PodUsage) string {
	return fmt.Sprintf("PASS %d workloads measured", len(pods))
}
