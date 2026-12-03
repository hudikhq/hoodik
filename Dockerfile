ARG BIN_DIR=amd64

FROM alpine:3.22

# Inherit build variables
ARG BIN_DIR

# Install required runtime dependencies using apk
RUN apk add --no-cache bash libgcc openssl tini tzdata

COPY $BIN_DIR/hoodik /usr/local/bin

COPY package/docker/entrypoint.sh /opt/

# Default listener is HTTPS on 5443 with a self-signed certificate.
# Set SSL_DISABLED=true for plain HTTP. HTTP_PORT / HTTP_ADDRESS override the
# defaults below. They are not passed as -p / -a, because those flags win over
# the environment.
EXPOSE 5443/tcp
ENV HTTP_ADDRESS 0.0.0.0
ENV HTTP_PORT 5443
ENV DATA_DIR "/data"
ENV RUST_LOG "hoodik=debug,auth=debug,error=debug,entity=debug,storage=debug,context=debug,util=debug,cryptfns=debug,actix_web=debug"

# Use Tini to ensure that our application responds to CTRL-C when run in the
# foreground without the Docker argument "--init" (which is actually another
# way of activating Tini, but cannot be enabled from inside the Docker image).
ENTRYPOINT ["/sbin/tini", "--", "/opt/entrypoint.sh"]
CMD ["/usr/local/bin/hoodik"]

