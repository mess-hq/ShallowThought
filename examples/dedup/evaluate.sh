#!/bin/sh
set -eu

# Use only the installed Go toolchain and the two files in this scratch directory.
export GOENV=off GOWORK=off GOTOOLCHAIN=local GO111MODULE=off GOPROXY=off CGO_ENABLED=0
case "$1" in
    version) exec go version ;;
    check|time)
        mv evaluator evaluator.go
        mv implementation implementation.go
        exec go run -trimpath evaluator.go implementation.go "$1"
        ;;
    *) exit 2 ;;
esac
