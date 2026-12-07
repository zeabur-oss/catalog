package main

import (
	"maps"

	"github.com/zeabur-oss/catalog/tools/internal/templates"
)

// Template e2e runs on kind with one node; templates fit on one node.
var templateTarget = target{kindDistribution, 1}

// templateArch is the only architecture a template's full test runs on.
const templateArch = "amd64"

// e2eValues combines shared and template-specific inputs for the full tier.
func e2eValues(t *templates.Template) templates.E2EValues {
	v := fullTemplateValues[t.ID]
	inputs := map[string]string{}
	for _, in := range t.Inputs {
		if s, ok := fullTemplateInputs[in.Name]; ok {
			inputs[in.Name] = s
		}
	}
	maps.Copy(inputs, v.Inputs)
	v.Inputs = inputs
	return v
}
