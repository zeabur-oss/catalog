package main

import (
	"cmp"
	"encoding/json"
	"errors"
	"fmt"
	"maps"
	"os"
	"os/exec"
	"path/filepath"
	"slices"
	"strings"
	"sync"
	"time"

	"k8s.io/apimachinery/pkg/version"

	"github.com/zeabur-oss/catalog/tools/internal/catalog"
	"github.com/zeabur-oss/catalog/tools/internal/templates"
)

// measurement is measurements/components/<id>.json for a
// component and measurements/templates/<id>.json for a template.
type measurement struct {
	Component    string        `json:"component,omitempty"`
	Template     string        `json:"template,omitempty"`
	Environments []Environment `json:"environments"`
}

// Results of a run. A reader treats any other value as not passed.
const (
	resultPassed = "passed"
	resultFailed = "failed"
)

// kindDistribution is the distribution of a kind cluster.
const kindDistribution = "kind"

// Platform is the OS and architecture of the nodes of a run.
type Platform struct {
	OS           string `json:"os"`
	Architecture string `json:"architecture"`
}

func (p Platform) String() string { return p.OS + "/" + p.Architecture }

// Environment is one run of a component or template test. distribution, nodes, platform,
// kubernetesVersion and distributionVersion identify it.
type Environment struct {
	// kind, k3s, rke2 or kubesolo. A reader ignores a value it does not know.
	Distribution string `json:"distribution"`
	// The nodes of the cluster: 1 or 3 on kind, 1 on a host distribution.
	Nodes    int      `json:"nodes"`
	Platform Platform `json:"platform"`
	// Empty when the cluster never answered.
	KubernetesVersion string `json:"kubernetesVersion,omitempty"`
	// The release of a distribution installed on the host. kind has none.
	DistributionVersion string `json:"distributionVersion,omitempty"`
	// passed or failed. A reader treats any other value as not passed.
	Result string `json:"result"`
	// The idle usage of one pod of each workload the run started.
	Pods []catalog.PodUsage `json:"pods,omitempty"`
	// The version of each release that the run installed.
	Versions []MeasuredVersion `json:"versions,omitempty"`
	// The Go module hash (h1:) of the component file, or of the template directory, that the run
	// installed.
	SourceDigest string `json:"sourceDigest,omitempty"`
	// The sourceDigest of each component that the run installed first, by ID.
	Dependencies map[string]string `json:"dependencies,omitempty"`
	// The pinned release of each add-on that the run installed on the host, by name.
	AddOns map[string]string `json:"addOns,omitempty"`
	// The day of the run, in UTC.
	MeasuredOn string `json:"measuredOn"`
}

// MeasuredVersion is the version of a component's release or of a template's image.
type MeasuredVersion struct {
	Release string `json:"release,omitempty"`
	Image   string `json:"image,omitempty"`
	Version string `json:"version,omitempty"`
	Digest  string `json:"digest,omitempty"`
}

// sameInputs reports whether e ran with the inputs of want, the result of inputs. A run on a host
// distribution reports the Kubernetes release of its distributionVersion, which want leaves empty.
func (e Environment) sameInputs(want Environment) bool {
	return e.Distribution == want.Distribution && e.Nodes == want.Nodes && e.Platform == want.Platform &&
		(want.KubernetesVersion == "" || e.KubernetesVersion == want.KubernetesVersion) &&
		e.DistributionVersion == want.DistributionVersion && e.SourceDigest == want.SourceDigest &&
		maps.Equal(e.Dependencies, want.Dependencies) && maps.Equal(e.AddOns, want.AddOns)
}

// same reports whether e and o are runs in the same environment.
func (e Environment) same(o Environment) bool {
	return e.Distribution == o.Distribution && e.Nodes == o.Nodes && e.Platform == o.Platform &&
		e.KubernetesVersion == o.KubernetesVersion && e.DistributionVersion == o.DistributionVersion
}

func compareEnvironments(a, b Environment) int {
	return cmp.Or(cmp.Compare(a.Distribution, b.Distribution), cmp.Compare(a.Nodes, b.Nodes),
		cmp.Compare(a.Platform.String(), b.Platform.String()), cmp.Compare(a.KubernetesVersion, b.KubernetesVersion),
		cmp.Compare(a.DistributionVersion, b.DistributionVersion))
}

// find returns the run in the environment of e, if any.
func (m *measurement) find(e Environment) (Environment, bool) {
	i := slices.IndexFunc(m.Environments, e.same)
	if i < 0 {
		return Environment{}, false
	}
	return m.Environments[i], true
}

// put replaces the run in the environment of e, or adds e.
func (m *measurement) put(e Environment) {
	if i := slices.IndexFunc(m.Environments, e.same); i >= 0 {
		m.Environments[i] = e
		return
	}
	m.Environments = append(m.Environments, e)
}

// environmentOf returns the environment of a cluster from the output of
// kubectl version -o json. tg is the target of the run.
func environmentOf(cfg config, tg target, kubectlVersion string) (Environment, error) {
	var v struct {
		ServerVersion version.Info `json:"serverVersion"`
	}
	if err := json.Unmarshal([]byte(kubectlVersion), &v); err != nil {
		return Environment{}, err
	}
	e := hostEnvironment(cfg, tg, "")
	e.Platform.OS, e.Platform.Architecture, _ = strings.Cut(v.ServerVersion.Platform, "/") // linux/amd64
	// v1.36.5+k3s1 and v1.35.7+kubesolo-v1.2.3 carry the distribution's release after the plus.
	git := v.ServerVersion.GitVersion
	e.KubernetesVersion, _, _ = strings.Cut(git, "+")
	if e.DistributionVersion != "" {
		// The cluster can run another release than the pin, such as with -cluster current.
		e.DistributionVersion = git
		if _, release, ok := strings.Cut(git, "+kubesolo-"); ok {
			e.DistributionVersion = release
		}
	}
	return e, nil
}

// runEnvironment returns the distribution, nodes and platform of a run on tg
// and linux/arch.
func runEnvironment(tg target, arch string) Environment {
	return Environment{Distribution: tg.distribution, Nodes: tg.nodes, Platform: Platform{"linux", arch}}
}

// hostEnvironment is runEnvironment with the pinned release of a host
// distribution.
func hostEnvironment(cfg config, tg target, arch string) Environment {
	e := runEnvironment(tg, arch)
	e.DistributionVersion = cfg.pinnedVersion(tg.distribution)
	return e
}

func measurementPath(id string) string {
	return filepath.Join("measurements", "components", id+".json")
}

func templateMeasurementPath(id string) string {
	return filepath.Join("measurements", "templates", id+".json")
}

// sourceDigest returns the sourceDigest of dir, the directory of a component or template, from
// `zeabur-catalog digest`, so that the API and the measurements share one definition.
func sourceDigest(dir string) (string, error) {
	bin, err := rustCLI()
	if err != nil {
		return "", err
	}
	out, err := catalog.Run(nil, bin, "digest", dir)
	return strings.TrimSpace(out), err
}

// deriveServices sets the services of each template from `zeabur-catalog services`, which reads
// them from the manifests as the API publishes them.
func deriveServices(all []*templates.Template) error {
	if len(all) == 0 {
		return nil
	}
	bin, err := rustCLI()
	if err != nil {
		return err
	}
	out, err := catalog.Run(nil, bin, "services")
	if err != nil {
		return err
	}
	var services map[string][]templates.Service
	if err := json.Unmarshal([]byte(out), &services); err != nil {
		return fmt.Errorf("zeabur-catalog services: %w", err)
	}
	for _, t := range all {
		t.Services = services[t.ID]
	}
	return nil
}

// startDir is the directory the command starts in, read before the tests change it.
var startDir, startDirErr = os.Getwd()

// rustCLI builds zeabur-catalog once and returns its path. The workspace is the first directory
// above startDir with a Cargo.toml.
var rustCLI = sync.OnceValues(func() (string, error) {
	root, err := startDir, startDirErr
	for err == nil {
		if _, err = os.Stat(filepath.Join(root, "Cargo.toml")); err == nil {
			break
		}
		parent := filepath.Dir(root)
		if parent == root {
			return "", errors.New("no Cargo.toml above the current directory")
		}
		root, err = parent, nil
	}
	if err != nil {
		return "", err
	}
	// Run in the workspace, so rustup finds rust-toolchain.toml even when the caller runs in a
	// temporary directory. Cargo names the executable it built, wherever its config puts it.
	args := []string{"build", "--locked", "-q", "-p", "zeabur-catalog", "--bin", "zeabur-catalog", "--message-format=json-render-diagnostics"}
	tool := "cargo"
	if kache, err := exec.LookPath("kache"); err == nil {
		tool, args = kache, append([]string{"cargo", "--"}, args...)
	}
	build := exec.Command(tool, args...)
	build.Dir = root
	var stderr strings.Builder
	build.Stderr = &stderr
	out, err := build.Output()
	if err != nil {
		return "", fmt.Errorf("cargo build: %w: %s", err, strings.TrimSpace(stderr.String()))
	}
	for line := range strings.Lines(string(out)) {
		var m struct {
			Reason     string  `json:"reason"`
			Executable *string `json:"executable"`
		}
		if json.Unmarshal([]byte(line), &m) == nil && m.Reason == "compiler-artifact" && m.Executable != nil {
			return *m.Executable, nil
		}
	}
	return "", errors.New("cargo build named no zeabur-catalog executable")
})

func today() string { return time.Now().UTC().Format(time.DateOnly) }

func releaseVersions(c *catalog.Component) []MeasuredVersion {
	var out []MeasuredVersion
	for _, r := range c.Releases {
		if r.Version != "" {
			out = append(out, MeasuredVersion{Release: r.Name, Version: r.Version})
		}
	}
	return out
}

// writeMeasurement records the usage of c in env, a run with the source
// digests of in, the result of inputs.
func writeMeasurement(c *catalog.Component, env, in Environment, res catalog.Result) error {
	m := readMeasurement(measurementPath(c.ID))
	m.Component = c.ID
	env.Result = resultPassed
	env.Pods = res.Pods
	env.Versions = releaseVersions(c)
	env.SourceDigest, env.Dependencies, env.AddOns = in.SourceDigest, in.Dependencies, in.AddOns
	env.MeasuredOn = today()
	m.put(env)
	return writeMeasurementFile(measurementPath(c.ID), m)
}

// markFailed records that the test of c failed in env, or before the cluster
// answered when env is nil. On a host distribution it also marks every run of the
// pinned release on linux/arch, so a failure before the cluster answered
// counts too. With no such run, it records nothing, because a component with
// no run already shows as untested. in holds the source digests of the run.
func markFailed(cfg config, tg target, arch string, c *catalog.Component, env *Environment, in Environment) error {
	m := readMeasurement(measurementPath(c.ID))
	m.Component = c.ID
	failed := func(e Environment) Environment {
		return Environment{Distribution: e.Distribution, Nodes: e.Nodes, Platform: e.Platform,
			KubernetesVersion: e.KubernetesVersion, DistributionVersion: e.DistributionVersion,
			Result: resultFailed, Versions: releaseVersions(c), SourceDigest: in.SourceDigest,
			Dependencies: in.Dependencies, AddOns: in.AddOns, MeasuredOn: today()}
	}
	if env != nil {
		m.put(failed(*env))
	}
	if tg.host() {
		host := hostEnvironment(cfg, tg, arch)
		for i, e := range m.Environments {
			if e.Distribution == host.Distribution && e.Platform == host.Platform && e.DistributionVersion == host.DistributionVersion {
				m.Environments[i] = failed(e)
			}
		}
	}
	return writeMeasurementFile(measurementPath(c.ID), m)
}

// writeTemplateMeasurement records the usage of tmpl in env, with the
// images in its manifest, and the source digests of in.
func writeTemplateMeasurement(tmpl *templates.Template, env, in Environment, pods []catalog.PodUsage, images []string) error {
	id := tmpl.ID
	path := templateMeasurementPath(id)
	m := readMeasurement(path)
	m.Template = id
	env.Result = resultPassed
	env.Pods = pods
	env.Versions = imageVersions(images)
	env.SourceDigest, env.Dependencies, env.AddOns = in.SourceDigest, in.Dependencies, in.AddOns
	env.MeasuredOn = today()
	m.put(env)
	return writeMeasurementFile(path, m)
}

// imageVersions returns the tag and the digest of each image reference.
func imageVersions(images []string) []MeasuredVersion {
	var out []MeasuredVersion
	for _, ref := range images {
		name, digest, _ := strings.Cut(ref, "@")
		v := MeasuredVersion{Image: name, Digest: digest}
		// A colon after the last slash starts a tag. A colon before it is a registry port.
		if i := strings.LastIndex(name, ":"); i > strings.LastIndex(name, "/") {
			v.Image, v.Version = name[:i], name[i+1:]
		}
		out = append(out, v)
	}
	return out
}

// readMeasurement returns the file at path, or an empty measurement when it
// is missing or not in the current format.
func readMeasurement(path string) measurement {
	m := measurement{}
	if data, err := os.ReadFile(path); err == nil {
		json.Unmarshal(data, &m)
	}
	return m
}

func writeMeasurementFile(path string, m measurement) error {
	slices.SortFunc(m.Environments, compareEnvironments)
	if m.Environments == nil {
		m.Environments = []Environment{}
	}
	return writeJSON(path, m)
}
