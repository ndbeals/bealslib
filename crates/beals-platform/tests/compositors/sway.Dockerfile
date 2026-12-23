# A headless sway for tests/wayland.rs: no screen, GPU or input devices. See run.sh.
FROM debian:trixie-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends sway foot fonts-dejavu-core hicolor-icon-theme \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --create-home tester
COPY each-test.sh /each-test.sh
USER tester
ENV LANG=C.UTF-8 BEALS_WAYLAND_TESTS=sway WLR_BACKENDS=headless WLR_RENDERER=pixman
CMD ["sh", "/each-test.sh"]
