package main

import (
	"fmt"
	"slices"
	"strings"

	"github.com/zeabur-oss/catalog/tools/internal/catalog"
)

// reason is what a run was asked to test.
// pick is what a run tests.
type pick struct {
	all   bool            // everything
	deps  map[string]bool // these, and what installs them
	exact map[string]bool // only these
}

func (p pick) has(id string, order []*catalog.Component) bool {
	if p.all || p.exact[id] || p.deps[id] {
		return true
	}
	for _, c := range order {
		if p.deps[c.ID] {
			return true
		}
	}
	return false
}

// choose selects named subjects, or the stale subjects when no IDs are given.
func choose(r *repo, ids []string, tg target, arch string) (pick, error) {
	if len(ids) == 0 {
		return stalePick(r, tg, arch)
	}
	p := pick{exact: map[string]bool{}}
	for _, id := range ids {
		if _, err := installOrder(r, id); err != nil {
			return pick{}, err
		}
		p.exact[id] = true
	}
	return p, nil
}

// stalePick is what a full run on tg and arch tests without IDs: each
// component and template whose inputs there have no passing run, and what
// installs it. An install without real credentials is never
// measured, so it is not stale on its own.
func stalePick(r *repo, tg target, arch string) (pick, error) {
	cfg, err := loadConfig()
	if err != nil {
		return pick{}, err
	}
	subs, err := subjects(r, tg, pick{all: true})
	if err != nil {
		return pick{}, err
	}
	p := pick{deps: map[string]bool{}}
	for _, s := range subs {
		_, path := s.Measurement(arch)
		if path == "" || fullUnready[s.ID()] {
			continue
		}
		// A subject that does not run on arch has no run there, and is not stale.
		if ok, err := runsOn(s, arch); err != nil {
			return pick{}, err
		} else if !ok {
			continue
		}
		want, err := inputs(r, cfg, s.ID(), tg, arch)
		if err != nil {
			return pick{}, err
		}
		if !slices.ContainsFunc(readMeasurement(path).Environments, func(e Environment) bool {
			return e.Result == resultPassed && e.sameInputs(want)
		}) {
			p.deps[s.ID()] = true
		}
	}
	return p, nil
}

// inputs returns what the repository decides about a run of id on tg and
// linux/arch: the source digest of id and of each component installed
// before it, and the releases that config/kubernetes.yaml pins, the
// Kubernetes release of kind, or the release of a host distribution and of
// its add-ons.
func inputs(r *repo, cfg config, id string, tg target, arch string) (Environment, error) {
	sub, ok := r.subjectOf(id)
	if !ok {
		return Environment{}, fmt.Errorf("unknown component or template %q", id)
	}
	src := sub.Source()
	order, err := sub.Order()
	if err != nil {
		return Environment{}, err
	}
	e := hostEnvironment(cfg, tg, arch)
	e.AddOns = cfg.pinnedAddOns(tg.distribution)
	if e.Distribution == kindDistribution {
		e.KubernetesVersion = cfg.E2E.Version
	}
	if e.SourceDigest, err = sourceDigest(src); err != nil {
		return Environment{}, err
	}
	for _, c := range order {
		if c.ID == id {
			continue
		}
		digest, err := sourceDigest(c.Dir())
		if err != nil {
			return Environment{}, err
		}
		if e.Dependencies == nil {
			e.Dependencies = map[string]string{}
		}
		e.Dependencies[c.ID] = digest
	}
	return e, nil
}

// splitIDs returns the IDs in list, separated by commas.
func splitIDs(list string) []string {
	var ids []string
	for _, id := range strings.Split(list, ",") {
		if id = strings.TrimSpace(id); id != "" {
			ids = append(ids, id)
		}
	}
	return ids
}
