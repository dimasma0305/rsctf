FROM python:3.13-alpine
COPY fixture.py /fixture.py
EXPOSE 8080
CMD ["python3", "-B", "/fixture.py"]
