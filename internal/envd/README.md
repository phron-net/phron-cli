# internal/envd: the Sandbox's own process and filesystem services

`phron sandbox exec` and `phron sandbox files` call a Sandbox's own services, which are E2B's envd
protocol: Connect `process.Process` and `filesystem.Filesystem`, and the `/files` HTTP route. The
protos are copied unmodified from [e2b-dev/E2B](https://github.com/e2b-dev/E2B), path
`spec/envd/process/process.proto` and `spec/envd/filesystem/filesystem.proto`, at commit
`75a7d664636b25d3393e90a69de41e8a47cf0aa7`, and are licensed Apache-2.0 by E2B.

The Go code is generated from `proto/` with protoc 29.5 and the plugins protoc-gen-go v1.36.12 and
protoc-gen-connect-go v1.20.0, run from the `proto` directory:

    protoc -I . --go_out=.. --go_opt=paths=source_relative \
      --go_opt=Mprocess/process.proto=github.com/phron-net/phron-cli/internal/envd/process\;process \
      --go_opt=Mfilesystem/filesystem.proto=github.com/phron-net/phron-cli/internal/envd/filesystem\;filesystem \
      --connect-go_out=.. --connect-go_opt=paths=source_relative \
      --connect-go_opt=Mprocess/process.proto=github.com/phron-net/phron-cli/internal/envd/process\;process \
      --connect-go_opt=Mfilesystem/filesystem.proto=github.com/phron-net/phron-cli/internal/envd/filesystem\;filesystem \
      process/process.proto filesystem/filesystem.proto

Regenerate only when the E2B protos change. The generated files are committed; nothing in the
build generates them.
