# The documentation site as one read-only image. The build context holds this
# file, nginx.conf and the verified static web root as ./site. The base image is
# pinned by digest and is updated in a reviewed change.
FROM nginxinc/nginx-unprivileged:1.27-alpine@sha256:65e3e85dbaed8ba248841d9d58a899b6197106c23cb0ff1a132b7bfe0547e4c0
USER root
# The receiver's health check runs curl inside the container.
RUN apk add --no-cache curl && rm -f /etc/nginx/conf.d/default.conf
COPY nginx.conf /etc/nginx/nginx.conf
COPY site/ /srv/site/
# The commit this image was built from, so a smoke test can tell it is the one serving.
ARG BUILD_ID=unknown
RUN printf '%s\n' "$BUILD_ID" > /srv/site/build-id.txt
RUN find /srv/site -type d -exec chmod 0755 {} + && find /srv/site -type f -exec chmod 0644 {} + \
    && chown -R root:root /srv/site /etc/nginx/nginx.conf && nginx -t
USER 65532:65532
EXPOSE 8080
CMD ["nginx", "-g", "daemon off;"]
