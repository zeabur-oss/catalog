# zeabur-catalog-kube

Run the Zeabur Catalog engine with the credentials and current context of a kubeconfig.
The CLI and cluster tests share the install and removal through the component Jobs, and the
template and readiness operations.
The operations wait on Kubernetes watches and take a deadline.
