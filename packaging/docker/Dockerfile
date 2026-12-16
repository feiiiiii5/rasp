FROM gcr.io/distroless/static-debian12
ARG TARGETARCH
COPY linux-${TARGETARCH}/rasp /usr/local/bin/rasp
WORKDIR /work
ENTRYPOINT ["/usr/local/bin/rasp"]
