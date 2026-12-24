## Introduction

[Gotenberg](https://gotenberg.dev/) is an API that makes PDF files. Your app sends it HTML, the address of a web page, or a Word, Excel or PowerPoint file, and gets a PDF back. Use it for invoices, reports and document previews.

This template runs one Gotenberg with Chromium and LibreOffice. It has no web page. Services in the same project call it, and every request needs a password.

## Getting started

1. In Zeabur OSS, open the `gotenberg` service. When **Overview** shows its replica as ready, the API is up.
2. Get the password. Open **Variables** and click the eye icon next to `GOTENBERG_API_BASIC_AUTH_PASSWORD`. Without Zeabur OSS, read Secret `gotenberg-secrets`, key `password`, with kubectl:

   ```sh
   kubectl -n <namespace> get secret gotenberg-secrets -o jsonpath='{.data.password}' | base64 -d
   ```

3. Give your app in the same project the address, the user and the password. The names of the variables are up to your app, for example:

   ```sh
   GOTENBERG_URL=http://gotenberg:3000
   GOTENBERG_USERNAME=gotenberg
   GOTENBERG_PASSWORD=<password>
   ```

4. Test it from a terminal of a service in the project that has `curl`. This makes `page.pdf` from a web page:

   ```sh
   curl -u 'gotenberg:<password>' http://gotenberg:3000/forms/chromium/convert/url \
     --form url=https://example.com -o page.pdf
   ```

   For HTML, send a file with the name `index.html`. For an Office document, use the other route:

   ```sh
   curl -u 'gotenberg:<password>' http://gotenberg:3000/forms/chromium/convert/html \
     --form files=@index.html -o page.pdf
   curl -u 'gotenberg:<password>' http://gotenberg:3000/forms/libreoffice/convert \
     --form files=@report.docx -o report.pdf
   ```

See [Convert with Chromium](https://gotenberg.dev/docs/convert-with-chromium/convert-html-to-pdf) and [Convert with LibreOffice](https://gotenberg.dev/docs/convert-with-libreoffice/convert-to-pdf) for page size, margins, headers and more.

## Configuration

### Convert content from strangers

If people can send your app their own HTML, links or documents, add these variables to the `gotenberg` service under **Variables** and restart it. Gotenberg then refuses private addresses, such as those of your other services:

```sh
CHROMIUM_DENY_PRIVATE_IPS=true
LIBREOFFICE_DENY_PRIVATE_IPS=true
API_DOWNLOAD_FROM_DENY_PRIVATE_IPS=true
WEBHOOK_DENY_PRIVATE_IPS=true
```

Your app can then no longer send Gotenberg the address of a page in the same project. Send the HTML instead. See [Configuration](https://gotenberg.dev/docs/configuration).

### Convert large documents

A request stops after 30 seconds. For longer conversions, set the variable `API_TIMEOUT`, for example to `120s`, and restart the service.

## Troubleshooting

### Requests return 401

The user name or the password is missing or wrong. The user name is `gotenberg`.

### A conversion fails or the service restarts

Read the **Logs** tab of the `gotenberg` service. If **Events** under **Deployments** shows `OOMKilled`, the document needed more memory. Raise **Maximum memory** under **Settings** → **Compute**, or convert fewer documents at the same time.
