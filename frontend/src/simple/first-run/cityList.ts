// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The cities the location step knows: `country;Portuguese name[=English name];latitude;longitude`, coordinates rounded to hundredths of a
 * degree. Written for this project from common knowledge, not copied from a list of somebody else
 * (docs/compliance/third-party.md#cities-and-world-map-of-the-simple-mode-task-440). The most important ones come first:
 * a search shows five.
 */
export const CITY_ROWS = `
BR;São Paulo;-23.55;-46.63
BR;Rio de Janeiro;-22.91;-43.17
BR;Brasília;-15.79;-47.88
BR;Recife;-8.05;-34.9
BR;Fortaleza;-3.73;-38.52
BR;Belém;-1.46;-48.5
BR;Manaus;-3.12;-60.02
BR;Belo Horizonte;-19.92;-43.94
BR;Curitiba;-25.43;-49.27
BR;Porto Alegre;-30.03;-51.23
BR;Cuiabá;-15.6;-56.1
AR;Buenos Aires;-34.6;-58.38
CL;Santiago;-33.45;-70.67
PE;Lima;-12.05;-77.04
CO;Bogotá;4.71;-74.07
MX;Cidade do México=Mexico City;19.43;-99.13
US;Miami;25.76;-80.19
US;Nova York=New York;40.71;-74.01
US;Los Angeles;34.05;-118.24
PT;Lisboa=Lisbon;38.72;-9.14
GB;Londres=London;51.51;-0.13
JP;Tóquio=Tokyo;35.68;139.69
AU;Sydney;-33.87;151.21
BR;Salvador;-12.97;-38.5
BR;Goiânia;-16.68;-49.25
BR;Campinas;-22.91;-47.06
BR;São Luís;-2.53;-44.3
BR;Maceió;-9.67;-35.74
BR;Natal;-5.79;-35.21
BR;Teresina;-5.09;-42.8
BR;João Pessoa;-7.12;-34.86
BR;Aracaju;-10.91;-37.07
BR;Campo Grande;-20.44;-54.65
BR;Florianópolis;-27.6;-48.55
BR;Vitória;-20.32;-40.34
BR;Porto Velho;-8.76;-63.9
BR;Macapá;0.03;-51.07
BR;Rio Branco;-9.97;-67.81
BR;Boa Vista;2.82;-60.67
BR;Palmas;-10.18;-48.33
BR;Santos;-23.96;-46.33
BR;São José dos Campos;-23.18;-45.88
BR;Ribeirão Preto;-21.18;-47.81
BR;Sorocaba;-23.5;-47.46
BR;Bauru;-22.31;-49.06
BR;São José do Rio Preto;-20.82;-49.38
BR;Presidente Prudente;-22.13;-51.39
BR;Piracicaba;-22.73;-47.65
BR;Uberlândia;-18.92;-48.28
BR;Uberaba;-19.75;-47.93
BR;Juiz de Fora;-21.76;-43.35
BR;Montes Claros;-16.73;-43.86
BR;Governador Valadares;-18.85;-41.95
BR;Joinville;-26.3;-48.85
BR;Blumenau;-26.92;-49.07
BR;Chapecó;-27.1;-52.62
BR;Londrina;-23.31;-51.16
BR;Maringá;-23.42;-51.94
BR;Cascavel;-24.96;-53.46
BR;Foz do Iguaçu;-25.55;-54.59
BR;Ponta Grossa;-25.09;-50.16
BR;Caxias do Sul;-29.17;-51.18
BR;Pelotas;-31.77;-52.34
BR;Santa Maria;-29.68;-53.81
BR;Passo Fundo;-28.26;-52.41
BR;Campos dos Goytacazes;-21.75;-41.32
BR;Petrópolis;-22.51;-43.18
BR;Feira de Santana;-12.27;-38.97
BR;Vitória da Conquista;-14.87;-40.84
BR;Ilhéus;-14.79;-39.05
BR;Barreiras;-12.15;-45
BR;Juazeiro do Norte;-7.21;-39.32
BR;Campina Grande;-7.23;-35.88
BR;Caruaru;-8.28;-35.98
BR;Petrolina;-9.39;-40.5
BR;Mossoró;-5.19;-37.34
BR;Sobral;-3.69;-40.35
BR;Imperatriz;-5.53;-47.48
BR;Marabá;-5.37;-49.12
BR;Santarém;-2.44;-54.71
BR;Sinop;-11.86;-55.51
BR;Rondonópolis;-16.47;-54.64
BR;Dourados;-22.22;-54.81
BR;Fernando de Noronha;-3.85;-32.42
AR;Córdoba;-31.42;-64.18
AR;Rosário=Rosario;-32.95;-60.64
AR;Mendoza;-32.89;-68.84
AR;Salta;-24.79;-65.41
AR;San Miguel de Tucumán;-26.82;-65.22
AR;Mar del Plata;-38;-57.55
AR;Neuquén;-38.95;-68.06
AR;Comodoro Rivadavia;-45.86;-67.48
AR;Ushuaia;-54.8;-68.3
UY;Montevidéu=Montevideo;-34.9;-56.19
UY;Salto;-31.38;-57.96
PY;Assunção=Asunción;-25.28;-57.63
PY;Ciudad del Este;-25.51;-54.61
CL;Antofagasta;-23.65;-70.4
CL;Valparaíso;-33.05;-71.62
CL;Concepción;-36.83;-73.05
CL;Puerto Montt;-41.47;-72.94
CL;Punta Arenas;-53.16;-70.91
CL;Ilha de Páscoa=Easter Island;-27.15;-109.43
BO;La Paz;-16.5;-68.15
BO;Santa Cruz de la Sierra;-17.78;-63.18
BO;Cochabamba;-17.39;-66.16
PE;Arequipa;-16.41;-71.54
PE;Trujillo;-8.11;-79.03
PE;Cusco;-13.52;-71.97
PE;Iquitos;-3.75;-73.25
EC;Quito;-0.18;-78.47
EC;Guayaquil;-2.19;-79.89
EC;Galápagos;-0.74;-90.31
CO;Medellín;6.24;-75.58
CO;Cali;3.45;-76.53
CO;Barranquilla;10.97;-74.8
CO;Cartagena;10.39;-75.51
CO;Bucaramanga;7.12;-73.12
VE;Caracas;10.48;-66.9
VE;Maracaibo;10.65;-71.65
VE;Ciudad Guayana;8.3;-62.72
GY;Georgetown;6.8;-58.16
SR;Paramaribo;5.85;-55.2
GF;Caiena=Cayenne;4.92;-52.31
PA;Cidade do Panamá=Panama City;8.98;-79.52
CR;San José;9.93;-84.08
NI;Manágua=Managua;12.11;-86.24
HN;Tegucigalpa;14.07;-87.19
SV;San Salvador;13.69;-89.22
GT;Cidade da Guatemala=Guatemala City;14.63;-90.51
BZ;Cidade de Belize=Belize City;17.5;-88.2
CU;Havana;23.11;-82.37
CU;Santiago de Cuba;20.02;-75.82
JM;Kingston;18;-76.79
HT;Porto Príncipe=Port-au-Prince;18.54;-72.34
DO;Santo Domingo;18.49;-69.93
PR;San Juan;18.47;-66.11
BS;Nassau;25.04;-77.35
BB;Bridgetown;13.1;-59.62
TT;Porto de Espanha=Port of Spain;10.65;-61.51
MX;Guadalajara;20.67;-103.35
MX;Monterrey;25.69;-100.32
MX;Puebla;19.04;-98.21
MX;Tijuana;32.51;-117.04
MX;Mérida;20.97;-89.62
MX;Cancún;21.16;-86.85
MX;Chihuahua;28.63;-106.07
MX;Hermosillo;29.07;-110.96
MX;La Paz;24.14;-110.31
MX;Oaxaca;17.07;-96.72
MX;Veracruz;19.17;-96.13
US;Washington;38.91;-77.04
US;Chicago;41.88;-87.63
US;Houston;29.76;-95.37
US;Dallas;32.78;-96.8
US;Phoenix;33.45;-112.07
US;Filadélfia=Philadelphia;39.95;-75.17
US;San Antonio;29.42;-98.49
US;San Diego;32.72;-117.16
US;São Francisco=San Francisco;37.77;-122.42
US;Seattle;47.61;-122.33
US;Portland;45.52;-122.68
US;Denver;39.74;-104.99
US;Boston;42.36;-71.06
US;Atlanta;33.75;-84.39
US;Orlando;28.54;-81.38
US;Tampa;27.95;-82.46
US;Jacksonville;30.33;-81.66
US;Charlotte;35.23;-80.84
US;Nova Orleans=New Orleans;29.95;-90.07
US;Austin;30.27;-97.74
US;El Paso;31.76;-106.49
US;Las Vegas;36.17;-115.14
US;Salt Lake City;40.76;-111.89
US;Minneapolis;44.98;-93.27
US;Detroit;42.33;-83.05
US;Cleveland;41.5;-81.69
US;Pittsburgh;40.44;-80
US;Kansas City;39.1;-94.58
US;St. Louis;38.63;-90.2
US;Nashville;36.16;-86.78
US;Memphis;35.15;-90.05
US;Oklahoma City;35.47;-97.52
US;Omaha;41.26;-95.93
US;Albuquerque;35.08;-106.65
US;Boise;43.62;-116.2
US;Billings;45.78;-108.5
US;Sacramento;38.58;-121.49
US;Anchorage;61.22;-149.9
US;Honolulu;21.31;-157.86
CA;Toronto;43.65;-79.38
CA;Montreal;45.5;-73.57
CA;Vancouver;49.28;-123.12
CA;Ottawa;45.42;-75.7
CA;Calgary;51.05;-114.07
CA;Edmonton;53.55;-113.49
CA;Winnipeg;49.9;-97.14
CA;Quebec;46.81;-71.21
CA;Halifax;44.65;-63.57
CA;St. John's;47.56;-52.71
CA;Whitehorse;60.72;-135.05
CA;Yellowknife;62.45;-114.37
GL;Nuuk;64.18;-51.72
BM;Hamilton;32.29;-64.78
PT;Porto;41.15;-8.61
PT;Coimbra;40.21;-8.43
PT;Faro;37.02;-7.93
PT;Funchal;32.65;-16.91
PT;Ponta Delgada;37.74;-25.67
ES;Madri=Madrid;40.42;-3.7
ES;Barcelona;41.39;2.17
ES;Sevilha=Seville;37.39;-5.99
ES;Valência=Valencia;39.47;-0.38
ES;Vigo;42.24;-8.72
ES;Las Palmas;28.12;-15.43
IE;Dublin;53.35;-6.26
GB;Manchester;53.48;-2.24
GB;Edimburgo=Edinburgh;55.95;-3.19
GB;Cardiff;51.48;-3.18
GB;Belfast;54.6;-5.93
IS;Reykjavík;64.15;-21.94
FR;Paris;48.86;2.35
FR;Lyon;45.76;4.84
FR;Marselha=Marseille;43.3;5.37
FR;Bordeaux;44.84;-0.58
FR;Brest;48.39;-4.49
BE;Bruxelas=Brussels;50.85;4.35
NL;Amsterdã=Amsterdam;52.37;4.9
DE;Berlim=Berlin;52.52;13.4
DE;Hamburgo=Hamburg;53.55;9.99
DE;Munique=Munich;48.14;11.58
DE;Frankfurt;50.11;8.68
CH;Zurique=Zurich;47.37;8.54
AT;Viena=Vienna;48.21;16.37
IT;Roma=Rome;41.9;12.5
IT;Milão=Milan;45.46;9.19
IT;Nápoles=Naples;40.85;14.27
DK;Copenhague=Copenhagen;55.68;12.57
NO;Oslo;59.91;10.75
SE;Estocolmo=Stockholm;59.33;18.07
FI;Helsinque=Helsinki;60.17;24.94
PL;Varsóvia=Warsaw;52.23;21.01
CZ;Praga=Prague;50.08;14.44
HU;Budapeste=Budapest;47.5;19.04
RO;Bucareste=Bucharest;44.43;26.1
BG;Sófia=Sofia;42.7;23.32
RS;Belgrado=Belgrade;44.79;20.45
GR;Atenas=Athens;37.98;23.73
UA;Kiev=Kyiv;50.45;30.52
RU;Moscou=Moscow;55.76;37.62
RU;São Petersburgo=Saint Petersburg;59.93;30.34
RU;Novosibirsk;55.03;82.92
RU;Vladivostok;43.12;131.89
TR;Istambul=Istanbul;41.01;28.98
TR;Ancara=Ankara;39.93;32.86
IL;Tel Aviv;32.09;34.78
SA;Riade=Riyadh;24.71;46.68
AE;Dubai;25.2;55.27
IR;Teerã=Tehran;35.69;51.39
IQ;Bagdá=Baghdad;33.31;44.37
EG;Cairo;30.04;31.24
MA;Casablanca;33.57;-7.59
DZ;Argel=Algiers;36.75;3.06
TN;Túnis=Tunis;36.81;10.18
SN;Dacar=Dakar;14.72;-17.47
CV;Praia;14.93;-23.51
CV;Mindelo;16.89;-24.98
GW;Bissau;11.86;-15.6
LR;Monróvia=Monrovia;6.3;-10.8
CI;Abidjan;5.36;-4.01
GH;Acra=Accra;5.6;-0.19
NG;Lagos;6.52;3.38
NG;Abuja;9.06;7.49
CM;Duala=Douala;4.05;9.7
ST;São Tomé;0.34;6.73
CD;Kinshasa;-4.32;15.31
AO;Luanda;-8.84;13.23
NA;Windhoek;-22.56;17.08
ZA;Cidade do Cabo=Cape Town;-33.92;18.42
ZA;Joanesburgo=Johannesburg;-26.2;28.05
MZ;Maputo;-25.97;32.58
KE;Nairóbi=Nairobi;-1.29;36.82
ET;Adis Abeba=Addis Ababa;9.03;38.74
MG;Antananarivo;-18.88;47.51
MU;Port Louis;-20.16;57.5
PK;Karachi;24.86;67.01
PK;Lahore;31.55;74.34
IN;Nova Délhi=New Delhi;28.61;77.21
IN;Mumbai;19.08;72.88
IN;Bangalore;12.97;77.59
IN;Calcutá=Kolkata;22.57;88.36
IN;Chennai;13.08;80.27
LK;Colombo;6.93;79.85
BD;Daca=Dhaka;23.81;90.41
NP;Catmandu=Kathmandu;27.72;85.32
TH;Bangkok;13.76;100.5
VN;Hanói=Hanoi;21.03;105.85
VN;Cidade de Ho Chi Minh=Ho Chi Minh City;10.82;106.63
MY;Kuala Lumpur;3.14;101.69
SG;Singapura=Singapore;1.35;103.82
ID;Jacarta=Jakarta;-6.21;106.85
TL;Díli=Dili;-8.56;125.57
PH;Manila;14.6;120.98
CN;Pequim=Beijing;39.9;116.41
CN;Xangai=Shanghai;31.23;121.47
CN;Cantão=Guangzhou;23.13;113.26
HK;Hong Kong;22.32;114.17
TW;Taipei;25.03;121.57
KR;Seul=Seoul;37.57;126.98
JP;Osaka;34.69;135.5
JP;Sapporo;43.06;141.35
JP;Fukuoka;33.59;130.4
JP;Naha;26.21;127.68
AU;Melbourne;-37.81;144.96
AU;Brisbane;-27.47;153.03
AU;Perth;-31.95;115.86
AU;Adelaide;-34.93;138.6
AU;Darwin;-12.46;130.84
AU;Hobart;-42.88;147.33
NZ;Auckland;-36.85;174.76
NZ;Wellington;-41.29;174.78
NZ;Christchurch;-43.53;172.64
FJ;Suva;-18.14;178.44
PF;Papeete;-17.54;-149.57
NC;Nouméa;-22.27;166.44
WS;Apia;-13.83;-171.77
GU;Hagåtña;13.47;144.75
`;
