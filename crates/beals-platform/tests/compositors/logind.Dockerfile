# A bus with python-dbusmock's logind for tests/session.rs. See run.sh.
FROM debian:trixie-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends dbus-daemon python3-dbusmock libglib2.0-bin \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --create-home tester
COPY each-test-logind.sh /each-test.sh
USER tester
ENV LANG=C.UTF-8 BEALS_LOGIND_TESTS=1
CMD ["sh", "/each-test.sh"]
