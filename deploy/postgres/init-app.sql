\getenv app_password PATRIMONIO_DB_APP_PASSWORD
CREATE ROLE patrimonio_app LOGIN PASSWORD :'app_password';
ALTER DATABASE patrimonio OWNER TO patrimonio_app;
